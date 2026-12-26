//! Where the memory locals of a function matter: the live ranges by which backends let locals that
//! are never live at the same time share a place on the stack (velt_codegen_cl `function/slots`,
//! velt_codegen_llvm `function/lifetimes.rs`).
//!
//! 1. **Live range.** A local's value matters from a write to a later read, so it is *live* at
//!    a point when some path reaches the point from an access (a write, possibly partial) and
//!    goes on to a read before any write of the whole local (strong liveness intersected with
//!    "maybe written", per block).
//! 2. **Pointers.** `p = &x` gives `p` (and what is computed from `p`: copies, offsets, casts,
//!    a `Ptr` returned by a call that received it) the *origin* `x`. Taking the address is an
//!    access of `x` (its range covers it) but reads nothing; each use of such a pointer (a
//!    dereference, a call argument, a memory copy or fill) counts as a read of `x` there. A
//!    callee only borrows its pointer arguments for the call (calls borrow,
//!    https://veltlang.com/docs/reference/memory/), and carries an argument's address out only
//!    through a `Ptr` result (docs/internals/contracts/README.md "Pointer arguments"), so the
//!    call is the last point it uses them. A pointer that leaves the function's registers
//!    (stored to memory, returned) makes `x` *escaped*: it shares with none. The
//!    exception is a function's out-pointer (its last param, which lowering names `ret.out`):
//!    the callee writes its result there without reading what was there, so a call that passes
//!    exactly `&x` for it writes all of `x`.
//!
//! The liveness walk of a local only visits blocks some access of it can reach: where no write
//! can have happened, a read has no value to keep (the intersection above drops those blocks
//! anyway). With the out-pointer writes, a temporary's walk stops at the call that writes it,
//! so the work grows with the function's length, not with its square (one walk back to the
//! entry per temporary). A walk that still visits more than `WALK_BUDGET` blocks (a value used
//! all over a long loop) stops, and its local shares with none.

use crate::vir::{
    self, BasicBlock, Callee, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

mod cfg;
mod live;
#[cfg(test)]
mod tests;
use cfg::Cfg;
pub use live::{Lifetimes, WALK_BUDGET};

/// Which locals live in memory: the aggregates and those whose address is taken.
pub fn memory_locals(function: &Function) -> Result<Vec<bool>, String> {
    let mut in_memory: Vec<bool> = (function.locals.iter())
        .map(|l| matches!(l.ty, Ty::Agg(_)))
        .collect();
    let addr_of = (function.blocks.iter())
        .flat_map(|b| &b.stmts)
        .filter_map(|s| match s {
            Stmt::Assign(_, Rvalue::AddrOf(p)) => Some(p),
            _ => None,
        });
    for place in addr_of {
        if matches!(place.proj.first(), Some(Proj::Deref(_))) {
            continue;
        }
        match in_memory.get_mut(place.local.0 as usize) {
            Some(m) => *m = true,
            None => return Err(format!("AddrOf of unknown local _{}", place.local.0)),
        }
    }
    Ok(in_memory)
}

/// The address `function` writes its result to (`ret.out`), where a loop of it that makes calls runs
/// without using it: kept in the frame, stored at the start and loaded where the result is written,
/// after the loops. In a register it is alive from the first instruction to the last, for one or
/// two writes, and a value the loop reads each turn gives way to it (Cranelift settles where a
/// value lives for the whole function).
pub fn out_beside_loops(function: &Function) -> Option<Local> {
    let out = Local(function.params.len().checked_sub(1)? as u32);
    let decl = &function.locals[out.0 as usize];
    if decl.name.as_deref() != Some("ret.out") || decl.ty != Ty::Ptr {
        return None;
    }
    let mut calls = false;
    let cyclic = Cfg::new(function).on_cycles();
    for (block, _) in function.blocks.iter().zip(cyclic).filter(|(_, c)| *c) {
        if block_names(block, out) {
            return None;
        }
        calls |= matches!(block.term, Terminator::Call { .. });
    }
    calls.then_some(out)
}

/// Whether `block` names local `l`.
fn block_names(block: &BasicBlock, l: Local) -> bool {
    let read = |o: &&Operand| matches!(o, Operand::Copy(p) if p.local == l);
    let written = block.stmts.iter().any(|s| match s {
        Stmt::Assign(to, Rvalue::AddrOf(of)) => to.local == l || of.local == l,
        Stmt::Assign(to, _) => to.local == l,
        _ => false,
    });
    let result = matches!(&block.term, Terminator::Call { dest: Some(d), .. } if d.local == l);
    written || result || crate::fingerprint::block_operands(block).iter().any(read)
}

/// Whether `f`'s last parameter is its out-pointer, which lowering names `ret.out` and `f` writes
/// before it reads it (vir.rs invariant 2): a caller may lend it a slot something else used.
pub fn has_out_pointer(f: &Function) -> bool {
    let last = f.params.len().wrapping_sub(1);
    f.ret == Ty::Unit
        && f.params.last() == Some(&Ty::Ptr)
        && f.locals.get(last).and_then(|l| l.name.as_deref()) == Some("ret.out")
}

/// How an access at a point uses a local's bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// Reads them (or may: a pointer use).
    Read,
    /// Takes their address: an access, but the bytes are read where the pointer is used.
    Addr,
    /// Writes part of them.
    Partial,
    /// Writes all of them.
    Full,
}

/// The pointer origins and the accesses of the shared locals.
pub struct Scan {
    /// Per local: the shared locals a value of it may point into (sorted).
    origins: Vec<Vec<u32>>,
    pub escaped: Vec<bool>,
    /// Per register local: `Some(x)` when every value it is given is `&x` for a shared local
    /// `x` (the whole local), so it points to exactly `x`.
    addr_of: Vec<Option<u32>>,
    /// Per shared local: its accesses as (block, point, kind), in program order.
    accesses: Vec<Vec<(u32, u32, Kind)>>,
    /// Per block: its first point (block start) and its last (block end). Points follow the
    /// blocks in reverse postorder, the order control reaches them, so a range is a short
    /// hull even where blocks are laid out apart from where they run (inlined code).
    bounds: Vec<(u32, u32)>,
    cfg: Cfg,
}

/// The value-producing parts of a statement or terminator, for the origin analysis.
struct Ctx<'a> {
    program: &'a vir::Program,
    in_memory: &'a [bool],
    shared: &'a [bool],
    locals: &'a [vir::LocalDecl],
}

impl Ctx<'_> {
    fn is_memory(&self, local: u32) -> bool {
        self.in_memory.get(local as usize).copied().unwrap_or(false)
    }

    /// The declared result of a call of `callee` (`None` for an unknown one).
    fn ret(&self, callee: &Callee) -> Option<Ty> {
        match callee {
            Callee::Func(id) => self.program.funcs.get(id.0 as usize).map(|f| f.ret),
            Callee::Extern(id) => self.program.externs.get(id.0 as usize).map(|e| e.ret),
            Callee::Ptr(through) => Some(through.ret),
        }
    }

    /// Whether a call of `callee` with `nargs` arguments passes its last one as the callee's
    /// out-pointer: the last param of a function, which lowering names `ret.out` and the
    /// callee writes before it reads it (vir.rs invariant 2).
    fn out_call(&self, callee: &Callee, nargs: usize) -> bool {
        let Callee::Func(id) = callee else {
            return false;
        };
        let Some(f) = self.program.funcs.get(id.0 as usize) else {
            return false;
        };
        nargs == f.params.len() && has_out_pointer(f)
    }

    /// Whether a register local of this type can carry a pointer.
    fn carries(&self, local: u32) -> bool {
        matches!(
            self.locals.get(local as usize).map(|l| l.ty),
            Some(Ty::Ptr | Ty::I64 | Ty::U64)
        )
    }
}

impl Scan {
    /// Of the locals `in_memory` ([`memory_locals`]), those `shared` may share.
    pub fn new(
        program: &vir::Program,
        function: &vir::Function,
        in_memory: &[bool],
        shared: &[bool],
    ) -> Scan {
        let n = function.locals.len();
        let ctx = Ctx {
            program,
            in_memory,
            shared,
            locals: &function.locals,
        };
        let mut scan = Scan {
            origins: vec![Vec::new(); n],
            escaped: vec![false; n],
            addr_of: addr_of(&ctx, function),
            accesses: vec![Vec::new(); n],
            bounds: vec![(0, 0); function.blocks.len()],
            cfg: Cfg::new(function),
        };
        // Origins and escapes: a flow-insensitive fixpoint (both only grow).
        loop {
            let mut changed = false;
            for block in &function.blocks {
                for s in &block.stmts {
                    changed |= scan.flow_stmt(&ctx, s);
                }
                changed |= scan.flow_term(&ctx, &block.term);
            }
            if !changed {
                break;
            }
        }
        // Accesses, in program order.
        let mut point = 0u32;
        for i in 0..scan.cfg.order.len() {
            let bi = scan.cfg.order[i] as usize;
            let block = &function.blocks[bi];
            let start = point;
            point += 1;
            let mut events = Vec::new();
            for s in &block.stmts {
                stmt_events(&ctx, &scan.origins, s, &mut events);
                scan.record(bi as u32, point, &mut events);
                point += 1;
            }
            term_events(&ctx, &scan.origins, &scan.addr_of, &block.term, &mut events);
            scan.record(bi as u32, point, &mut events);
            point += 1;
            scan.bounds[bi] = (start, point);
            point += 1;
        }
        scan
    }

    fn record(&mut self, block: u32, point: u32, events: &mut Vec<(u32, Kind)>) {
        for (local, kind) in events.drain(..) {
            if let Some(a) = self.accesses.get_mut(local as usize) {
                a.push((block, point, kind));
            }
        }
    }

    /// The origins of `op`'s value.
    fn value_origins(&self, ctx: &Ctx, op: &Operand, out: &mut Vec<u32>) {
        if let Operand::Copy(p) = op {
            if p.proj.is_empty() && !ctx.is_memory(p.local.0) {
                out.extend_from_slice(&self.origins[p.local.0 as usize]);
            }
        }
    }

    /// The origins of `&place`.
    fn addr_origins(&self, ctx: &Ctx, place: &Place, out: &mut Vec<u32>) {
        let local = place.local.0;
        if ctx.is_memory(local) {
            if !place.proj.iter().any(|p| matches!(p, Proj::Deref(_)))
                && ctx.shared.get(local as usize).copied().unwrap_or(false)
            {
                out.push(local);
            }
        } else if matches!(place.proj.first(), Some(Proj::Deref(_))) {
            out.extend_from_slice(&self.origins[local as usize]);
        }
    }

    fn rvalue_origins(&self, ctx: &Ctx, rv: &Rvalue, out: &mut Vec<u32>) {
        match rv {
            Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => {
                self.value_origins(ctx, a, out)
            }
            Rvalue::Binary(_, a, b) => {
                self.value_origins(ctx, a, out);
                self.value_origins(ctx, b, out);
            }
            Rvalue::AddrOf(p) => self.addr_origins(ctx, p, out),
            Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                for o in ops {
                    self.value_origins(ctx, o, out);
                }
            }
        }
    }

    /// A value with `origins` goes to `dest`: a register local that can hold a pointer gets
    /// them, any other destination makes them escape. Returns whether anything changed.
    fn flow_into(&mut self, ctx: &Ctx, dest: &Place, origins: &mut Vec<u32>) -> bool {
        if origins.is_empty() {
            return false;
        }
        origins.sort_unstable();
        origins.dedup();
        let local = dest.local.0;
        if dest.proj.is_empty() && !ctx.is_memory(local) {
            if !ctx.carries(local) {
                return false;
            }
            let have = &mut self.origins[local as usize];
            let before = have.len();
            have.extend_from_slice(origins);
            have.sort_unstable();
            have.dedup();
            have.len() != before
        } else {
            self.escape(origins)
        }
    }

    fn escape(&mut self, origins: &[u32]) -> bool {
        let mut changed = false;
        for &o in origins {
            if let Some(e) = self.escaped.get_mut(o as usize) {
                changed |= !*e;
                *e = true;
            }
        }
        changed
    }

    fn flow_stmt(&mut self, ctx: &Ctx, s: &Stmt) -> bool {
        let Stmt::Assign(dest, rv) = s else {
            return false;
        };
        let mut origins = Vec::new();
        self.rvalue_origins(ctx, rv, &mut origins);
        self.flow_into(ctx, dest, &mut origins)
    }

    fn flow_term(&mut self, ctx: &Ctx, t: &Terminator) -> bool {
        match t {
            Terminator::Call {
                callee, args, dest, ..
            } => {
                // Only a pointer result can carry an argument's address back.
                let Some(dest) = dest else {
                    return false;
                };
                if ctx.ret(callee) != Some(Ty::Ptr) {
                    return false;
                }
                let mut origins = Vec::new();
                for a in args {
                    self.value_origins(ctx, a, &mut origins);
                }
                self.flow_into(ctx, dest, &mut origins)
            }
            Terminator::Return(op) => {
                let mut origins = Vec::new();
                self.value_origins(ctx, op, &mut origins);
                self.escape(&origins)
            }
            _ => false,
        }
    }
}

/// Per register local: the shared local `x` when its only values are `&x` (`Scan::addr_of`).
fn addr_of(ctx: &Ctx, function: &vir::Function) -> Vec<Option<u32>> {
    // Per local: `None` before any value, then `Some(Some(x))` while every value was `&x`.
    let mut seen: Vec<Option<Option<u32>>> = vec![None; function.locals.len()];
    let mut give = |dest: &Place, value: Option<u32>| {
        let value = if dest.proj.is_empty() { value } else { None };
        if let Some(s) = seen.get_mut(dest.local.0 as usize) {
            *s = match *s {
                None => Some(value),
                Some(v) if v == value => Some(v),
                Some(_) => Some(None),
            };
        }
    };
    for block in &function.blocks {
        for s in &block.stmts {
            if let Stmt::Assign(dest, rv) = s {
                let x = match rv {
                    Rvalue::AddrOf(p)
                        if p.proj.is_empty()
                            && ctx.is_memory(p.local.0)
                            && ctx.shared.get(p.local.0 as usize).copied().unwrap_or(false) =>
                    {
                        Some(p.local.0)
                    }
                    _ => None,
                };
                give(dest, x);
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            give(d, None);
        }
    }
    seen.into_iter()
        .enumerate()
        .map(|(i, s)| match s {
            Some(Some(x)) if !ctx.is_memory(i as u32) => Some(x),
            _ => None,
        })
        .collect()
}

/// The accesses `place` makes: to its local's bytes when the local is in memory (`kind` for
/// a destination, a read otherwise), through the pointer it dereferences otherwise.
fn place_events(
    ctx: &Ctx,
    origins: &[Vec<u32>],
    place: &Place,
    kind: Kind,
    out: &mut Vec<(u32, Kind)>,
) {
    let local = place.local.0;
    if ctx.is_memory(local) {
        let derefs = place.proj.iter().any(|p| matches!(p, Proj::Deref(_)));
        let kind = match kind {
            // Writing through a pointer stored in the local only reads the local.
            _ if derefs => Kind::Read,
            Kind::Full if !place.proj.is_empty() => Kind::Partial,
            k => k,
        };
        out.push((local, kind));
    } else if matches!(place.proj.first(), Some(Proj::Deref(_))) {
        pointer_use(origins, local, out);
    }
}

/// A use of register local `local` as a pointer: a read of everything it may point into.
fn pointer_use(origins: &[Vec<u32>], local: u32, out: &mut Vec<(u32, Kind)>) {
    if let Some(o) = origins.get(local as usize) {
        out.extend(o.iter().map(|&x| (x, Kind::Read)));
    }
}

fn operand_events(ctx: &Ctx, origins: &[Vec<u32>], op: &Operand, out: &mut Vec<(u32, Kind)>) {
    if let Operand::Copy(p) = op {
        place_events(ctx, origins, p, Kind::Read, out);
    }
}

/// A pointer operand handed to code that may read or write through it.
fn pointer_operand(ctx: &Ctx, origins: &[Vec<u32>], op: &Operand, out: &mut Vec<(u32, Kind)>) {
    operand_events(ctx, origins, op, out);
    if let Operand::Copy(p) = op {
        if p.proj.is_empty() && !ctx.is_memory(p.local.0) {
            pointer_use(origins, p.local.0, out);
        }
    }
}

/// A statement's accesses: reads (and pointer uses) first, then the write.
fn stmt_events(ctx: &Ctx, origins: &[Vec<u32>], s: &Stmt, out: &mut Vec<(u32, Kind)>) {
    match s {
        Stmt::Assign(dest, rv) => {
            match rv {
                Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => {
                    operand_events(ctx, origins, a, out)
                }
                Rvalue::Binary(_, a, b) => {
                    operand_events(ctx, origins, a, out);
                    operand_events(ctx, origins, b, out);
                }
                Rvalue::AddrOf(p) => {
                    // Taking the address of a memory local is an access (its range then
                    // covers the pointer) that reads nothing, unless the place goes through
                    // a pointer the local holds.
                    let local = p.local.0;
                    if ctx.is_memory(local) {
                        let derefs = p.proj.iter().any(|q| matches!(q, Proj::Deref(_)));
                        out.push((local, if derefs { Kind::Read } else { Kind::Addr }));
                    }
                }
                Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                    for o in ops {
                        operand_events(ctx, origins, o, out);
                    }
                }
            }
            // An aggregate of another layout than the local's writes only its own fields.
            let whole = match rv {
                Rvalue::Aggregate(id, _) => ctx
                    .locals
                    .get(dest.local.0 as usize)
                    .is_some_and(|l| l.ty == Ty::Agg(*id)),
                _ => true,
            };
            let kind = if whole { Kind::Full } else { Kind::Partial };
            place_events(ctx, origins, dest, kind, out);
        }
        Stmt::MemCopy { dst, src, .. } => {
            pointer_operand(ctx, origins, src, out);
            pointer_operand(ctx, origins, dst, out);
        }
        Stmt::MemCopyDyn { dst, src, len, .. } => {
            pointer_operand(ctx, origins, src, out);
            operand_events(ctx, origins, len, out);
            pointer_operand(ctx, origins, dst, out);
        }
        Stmt::MemSet { dst, byte, len } => {
            operand_events(ctx, origins, byte, out);
            operand_events(ctx, origins, len, out);
            pointer_operand(ctx, origins, dst, out);
        }
        Stmt::Nop => {}
    }
}

fn term_events(
    ctx: &Ctx,
    origins: &[Vec<u32>],
    addr_of: &[Option<u32>],
    t: &Terminator,
    out: &mut Vec<(u32, Kind)>,
) {
    match t {
        Terminator::Branch { cond: op, .. }
        | Terminator::Switch { value: op, .. }
        | Terminator::Return(op) => pointer_operand(ctx, origins, op, out),
        Terminator::Call {
            callee, args, dest, ..
        } => {
            if let Callee::Ptr(through) = callee {
                pointer_operand(ctx, origins, &through.target, out);
            }
            let out_call = ctx.out_call(callee, args.len());
            for (i, a) in args.iter().enumerate() {
                // Exactly `&x` as the callee's out-pointer: the call writes all of `x`.
                let whole = match a {
                    Operand::Copy(p) if out_call && i + 1 == args.len() && p.proj.is_empty() => {
                        addr_of.get(p.local.0 as usize).copied().flatten()
                    }
                    _ => None,
                };
                match whole {
                    Some(x) => out.push((x, Kind::Full)),
                    None => pointer_operand(ctx, origins, a, out),
                }
            }
            if let Some(dest) = dest {
                place_events(ctx, origins, dest, Kind::Full, out);
            }
        }
        Terminator::Goto(_) | Terminator::Unreachable => {}
    }
}
