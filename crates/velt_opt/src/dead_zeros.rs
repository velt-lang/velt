//! A constant put into a scalar local that no path reads before the local is assigned again goes.
//!
//! Lowering gives the parts of a value that is dropped later an empty value at the function's
//! start (a function value's code and environment: two null pointers), and `sroa` makes them
//! locals of their own. Where the value is then made on the one path that uses it, the local has
//! two assignments, the zero and the real one, and no pass that follows a local by its one
//! definition (`copyprop`, `constfold`'s calls through a constant, `const_fields`) sees through
//! it: a closure made and called in one function was called through a pointer the optimizer
//! itself had just written there, and never inlined. `dce` keeps the zero, as the local is read.
//!
//! A store `l = constant` is dead when, from right after it, every path assigns the whole of `l`
//! before it reads it, or ends. Only locals that can be followed as values are looked at (scalar,
//! their address never taken), only those with a constant store and another assignment, and only
//! those that get a function's address: what is known of any other value is worth little here. A call's
//! result counts as no assignment: where the call unwinds it is not written.

use velt_vir::vir::{Const, Function, Local, Operand, Rvalue, Stmt};

use crate::locals::Usage;
use crate::srclocs::retain_stmts;
use crate::visit::{stmt_places, successors, term_places, PlaceUse};

/// Removes the dead constant stores of `func`; returns whether any went.
pub(crate) fn run(func: &mut Function) -> bool {
    let usage = Usage::of(func);
    // The locals that get a function's address somewhere.
    let mut code = vec![false; func.locals.len()];
    for stmt in func.blocks.iter().flat_map(|b| &b.stmts) {
        if let Stmt::Assign(dst, Rvalue::Use(Operand::Const(Const::Func(_), _))) = stmt {
            code[dst.local.0 as usize] |= dst.proj.is_empty();
        }
    }
    if !code.contains(&true) {
        return false;
    }
    // The candidates, numbered: per local its number, if it is one.
    let mut number: Vec<Option<u32>> = vec![None; func.locals.len()];
    let mut count = 0u32;
    for block in &func.blocks {
        for stmt in &block.stmts {
            let Stmt::Assign(dst, Rvalue::Use(Operand::Const(..))) = stmt else {
                continue;
            };
            let l = dst.local;
            let is_param = (l.0 as usize) < func.params.len();
            if dst.proj.is_empty()
                && !is_param
                && code[l.0 as usize]
                && number[l.0 as usize].is_none()
                && usage.is_register(l)
                && usage.get(l).defs > 1
            {
                number[l.0 as usize] = Some(count);
                count += 1;
            }
        }
    }
    if count == 0 {
        return false;
    }
    let words = (count as usize).div_ceil(64);
    let of = |l: Local| number.get(l.0 as usize).copied().flatten();
    let set = |bits: &mut [u64], n: u32| bits[n as usize / 64] |= 1 << (n % 64);
    let clear = |bits: &mut [u64], n: u32| bits[n as usize / 64] &= !(1 << (n % 64));
    let has = |bits: &[u64], n: u32| bits[n as usize / 64] >> (n % 64) & 1 == 1;
    // One step back over a statement: what it assigns whole is dead before it, what it reads live.
    let stmt_back = |live: &mut [u64], stmt: &Stmt| {
        if let Stmt::Assign(dst, _) = stmt {
            if let (true, Some(n)) = (dst.proj.is_empty(), of(dst.local)) {
                clear(live, n);
            }
        }
        stmt_places(stmt, &mut |p, how| {
            let whole_write = how == PlaceUse::Write && p.proj.is_empty();
            if let (false, Some(n)) = (whole_write, of(p.local)) {
                set(live, n);
            }
        });
    };
    let term_back = |live: &mut [u64], block: &velt_vir::vir::BasicBlock| {
        term_places(&block.term, &mut |p, how| {
            let whole_write = how == PlaceUse::Write && p.proj.is_empty();
            if let (false, Some(n)) = (whole_write, of(p.local)) {
                set(live, n);
            }
        });
    };
    // Live at each block's start, to a fixed point.
    let blocks = func.blocks.len();
    let mut live_in = vec![0u64; blocks * words];
    let mut live = vec![0u64; words];
    loop {
        let mut grew = false;
        for bi in (0..blocks).rev() {
            let block = &func.blocks[bi];
            live.iter_mut().for_each(|w| *w = 0);
            for s in successors(&block.term) {
                let at = s.0 as usize * words;
                for (w, from) in live.iter_mut().zip(&live_in[at..at + words]) {
                    *w |= from;
                }
            }
            term_back(&mut live, block);
            block
                .stmts
                .iter()
                .rev()
                .for_each(|s| stmt_back(&mut live, s));
            let at = bi * words;
            for (to, w) in live_in[at..at + words].iter_mut().zip(&live) {
                grew |= *to | w != *to;
                *to |= w;
            }
        }
        if !grew {
            break;
        }
    }
    // The constant stores into locals dead right after them.
    let mut changed = false;
    for bi in 0..blocks {
        let block = &func.blocks[bi];
        live.iter_mut().for_each(|w| *w = 0);
        for s in successors(&block.term) {
            let at = s.0 as usize * words;
            for (w, from) in live.iter_mut().zip(&live_in[at..at + words]) {
                *w |= from;
            }
        }
        term_back(&mut live, block);
        let mut dead = vec![false; block.stmts.len()];
        for (si, stmt) in block.stmts.iter().enumerate().rev() {
            if let Stmt::Assign(dst, Rvalue::Use(Operand::Const(..))) = stmt {
                if let (true, Some(n)) = (dst.proj.is_empty(), of(dst.local)) {
                    dead[si] = !has(&live, n);
                }
            }
            if !dead[si] {
                stmt_back(&mut live, stmt);
            }
        }
        if dead.contains(&true) {
            let mut si = 0;
            changed |= retain_stmts(func, bi, |_| {
                si += 1;
                !dead[si - 1]
            });
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::builder::*;
    use crate::testkit::validate::assert_valid;
    use velt_vir::vir::{BinOp, Callee, Const, FuncId, Rvalue, Ty};

    /// `main(c)`: `code = 0`, then where `c` is set, or always, `code = address`, then a test
    /// of `code` where `read_early` asks before the second store, and a call through it.
    fn stores_left(always: bool, read_early: bool, address: bool) -> usize {
        let mut pb = ProgramBuilder::new();
        let mut fb = FuncBuilder::internal("one", &[], Ty::I64);
        let b = fb.block();
        fb.ret(b, int(1, Ty::I64));
        let one: FuncId = pb.add(fb.finish());
        let mut fb = FuncBuilder::export("main", &[Ty::Bool], Ty::I64);
        let (c, code) = (fb.param(0), fb.local(Ty::Ptr));
        let (none, r) = (fb.local(Ty::Bool), fb.local(Ty::I64));
        let b = fb.block();
        let (sets, on, calls, out) = (fb.block(), fb.block(), fb.block(), fb.block());
        fb.assign(b, code, Rvalue::Use(int(0, Ty::Ptr)));
        fb.assign(b, r, Rvalue::Use(int(0, Ty::I64)));
        if read_early {
            fb.assign(b, none, bin(BinOp::Eq, copy_local(code), int(0, Ty::Ptr)));
            fb.branch(b, none, sets, on);
        } else if always {
            fb.goto(b, sets);
        } else {
            fb.branch(b, c, sets, on);
        }
        let value = match address {
            true => Operand::Const(Const::Func(one), Ty::Ptr),
            false => int(0, Ty::Ptr),
        };
        fb.assign(sets, code, Rvalue::Use(value));
        fb.goto(sets, on);
        fb.assign(on, none, bin(BinOp::Eq, copy_local(code), int(0, Ty::Ptr)));
        fb.branch(on, none, out, calls);
        let callee = Callee::ptr(copy_local(code), vec![], Ty::I64);
        let b = fb.call(calls, callee, vec![], Some(r));
        fb.goto(b, out);
        fb.ret(out, copy_local(r));
        let main = pb.add(fb.finish());
        let mut p = pb.finish();
        run(&mut p.funcs[main.0 as usize]);
        assert_valid(&p);
        (p.funcs[main.0 as usize].blocks.iter())
            .flat_map(|b| &b.stmts)
            .filter(|s| matches!(s, Stmt::Assign(d, _) if d.local == code))
            .count()
    }

    #[test]
    fn a_zero_nothing_reads_before_the_address_goes() {
        assert_eq!(stores_left(true, false, true), 1);
    }

    #[test]
    fn a_zero_that_may_be_read_stays() {
        assert_eq!(stores_left(false, false, true), 2);
        assert_eq!(stores_left(true, true, true), 2);
    }

    #[test]
    fn a_local_that_gets_no_address_is_left_alone() {
        assert_eq!(stores_left(true, false, false), 2);
    }
}
