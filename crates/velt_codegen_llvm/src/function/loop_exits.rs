//! Loop results frozen where they leave their loop, in functions with many loops (#4327).
//!
//! LLVM's loop strength reduction asks, for every loop, which instructions use its induction
//! variables, and `IVUsers` follows those users out of the loop through every instruction that
//! is no phi. When the results of many loops are added up after them (velt inlines functions
//! called once, so `t += f0(); t += f1(); …` becomes one function of many loops, and
//! reassociation gathers the additions into one chain), each loop's walk goes down the whole
//! chain, and LSR builds a SCEV for every partial sum, which holds the terms of every loop
//! before: quadratic in the loops of the function (`bench/compile/held_closures.py`: at 25
//! loops, 12G of clang's instructions in LSR alone, against 0.14G with this).
//!
//! A `freeze` stops the walk: SCEV sees through no `freeze` of a value that may be poison, so
//! the chain past it is no longer an induction variable's user. It compiles to no instruction.
//! So in a function with at least [`MIN_LOOPS`] loops, an integer local is frozen at the start
//! of a block a loop exits to when the loop carries it (it is live at the loop's header), code
//! after the loop reads it, the block is in no loop, and outside the loops its value reaches an
//! addition, subtraction or multiplication: a load, a `freeze` and a store on the local's slot,
//! which `mem2reg` turns into a `freeze` of the value the loop left. Each condition keeps the
//! freezes off a shape where they cost run time (the comments in [`frozen`] and [`summed`]). IndVars still
//! rewrites an exit value through the `freeze`'s operand (a closed form such as `n * (n - 1) / 2`
//! for `s += i`), and a `freeze` of a value known not to be poison folds away. Only code after
//! the loop sees such a value as opaque to SCEV.
//!
//! A function with a loop also freezes the integer it returns: velt inlines only so much into
//! one function (`velt_opt::inline`'s caller limit), and LLVM then inlines the rest of the
//! functions called once (`inlining::Caps`), each with its loop, into the same caller. Their
//! results meet in the caller's additions through their returns (at 100 such functions, 60 were
//! left to LLVM: LSR took 5.6G instructions with the loop exits frozen, 1.0G with the returns
//! too, as much as the same loops printing their results instead of adding them).
//!
//! Locals whose address is taken are left alone (they live in memory, which SCEV does not
//! follow), and so are floats (no SCEV) and cleanup pads (an unwind edge leaves no result).

use velt_vir::vir::{self, BinOp, BlockId, Callee, Operand, Rvalue, Stmt, Terminator};

/// The fewest loops a function has before its loop results are frozen: below it, LSR's walk
/// stays short, and most functions are left as they were.
pub(super) const MIN_LOOPS: usize = 4;

/// What [`frozen`] freezes in a function.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Frozen {
    /// Per block, the locals frozen at its start (ascending); empty everywhere in a function
    /// with fewer than [`MIN_LOOPS`] loops.
    pub at: Vec<Vec<u32>>,
    /// The function has a loop and returns an integer: the value it returns is frozen too. LLVM
    /// inlines a function called once wherever velt did not (`inlining::Caps`), so a loop's
    /// result reaches the caller's additions through the return, whatever the caller's loops.
    pub ret: bool,
}

/// What `function` freezes (module docs).
pub(super) fn frozen(function: &vir::Function) -> Frozen {
    let n = function.blocks.len();
    let mut out = vec![Vec::new(); n];
    if n == 0 {
        return Frozen::default();
    }
    let succ: Vec<Vec<usize>> = (function.blocks.iter())
        .map(|b| successors(&b.term))
        .collect();
    let dom = Dominators::of(&succ);
    let bodies = loops(&succ, &dom);
    let ret = !bodies.is_empty() && function.ret.is_int();
    if bodies.len() < MIN_LOOPS {
        return Frozen { at: out, ret };
    }
    let mut in_loop = vec![false; n];
    for &b in bodies.iter().flat_map(|(_, body)| body) {
        in_loop[b] = true;
    }
    let taken = address_taken(function);
    let int = |l: u32| {
        let i = l as usize;
        !taken[i] && function.locals.get(i).is_some_and(|d| d.ty.is_int())
    };
    let summed = summed(function, &in_loop, &int);
    // Candidates: integer locals a loop assigns whose value reaches an addition after the
    // loops. Only those enter the liveness, so a big function's thousands of temporaries cost
    // it nothing.
    let mut candidate = vec![false; function.locals.len()];
    for &b in bodies.iter().flat_map(|(_, body)| body) {
        for p in dests(&function.blocks[b]) {
            let l = p.local.0 as usize;
            if p.proj.is_empty() && summed[l] && int(p.local.0) {
                candidate[l] = true;
            }
        }
    }
    if !candidate.contains(&true) {
        return Frozen { at: out, ret };
    }
    let live = Live::of(function, &succ, &|l| candidate[l as usize]);
    for (head, body) in &bodies {
        // Only what the loop carries from one iteration to the next (live at its header): a
        // temporary of one iteration that an exit reads, such as an index a failed bounds
        // check prints, is left (frozen, it kept `(x + dx + n) % n` a division in
        // `bench/typical/grid.velt`).
        let mut assigned: Vec<u32> = Vec::new();
        for &b in body {
            for p in dests(&function.blocks[b]) {
                let l = p.local.0;
                if p.proj.is_empty() && candidate[l as usize] && live.at_start(*head, l) {
                    assigned.push(l);
                }
            }
        }
        if assigned.is_empty() {
            continue;
        }
        for &b in body {
            let normal = match &function.blocks[b].term {
                Terminator::Call { next, .. } => vec![next.0 as usize],
                t => successors(t),
            };
            for e in normal {
                // Only exits outside every loop: an inner loop's exit inside an outer loop
                // (a map's probe loop inlined into a loop over the input) runs at every outer
                // iteration, and its freezes there stop LLVM from optimizing the outer loop.
                if e < n && !in_loop[e] {
                    // Only what code after the loop reads: a big function's loops assign many
                    // locals that die in them (inspect_layout_parse's `entry` froze 27,197 of
                    // them without this, its IR almost three times as large).
                    let read = assigned.iter().filter(|&&l| live.at_start(e, l));
                    out[e].extend(read);
                }
            }
        }
    }
    for locals in &mut out {
        locals.sort_unstable();
        locals.dedup();
    }
    Frozen { at: out, ret }
}

/// The natural loops of a function by header: the header and the blocks reachable from block 0
/// that reach one of its back edges' sources without passing the header. Each body is a list
/// of its blocks, so the work is the sum of the bodies' sizes, not loops times blocks.
fn loops(succ: &[Vec<usize>], dom: &Dominators) -> Vec<(usize, Vec<usize>)> {
    let n = succ.len();
    // Per header, the sources of its back edges.
    let mut slot = vec![usize::MAX; n];
    let mut latches: Vec<(usize, Vec<usize>)> = Vec::new();
    for (u, ss) in succ.iter().enumerate() {
        for &h in ss {
            if h >= n || !dom.reached(u) || !dom.dominates(h, u) {
                continue;
            }
            if slot[h] == usize::MAX {
                slot[h] = latches.len();
                latches.push((h, Vec::new()));
            }
            latches[slot[h]].1.push(u);
        }
    }
    let mut seen = vec![usize::MAX; n];
    let mut bodies = Vec::with_capacity(latches.len());
    for (k, (h, mut work)) in latches.into_iter().enumerate() {
        seen[h] = k;
        let mut body = vec![h];
        while let Some(b) = work.pop() {
            if seen[b] == k {
                continue;
            }
            seen[b] = k;
            body.push(b);
            let preds = dom.preds[b].iter().copied();
            work.extend(preds.filter(|&p| dom.reached(p)));
        }
        bodies.push((h, body));
    }
    bodies
}

/// The places a block assigns whole or in part: its statements' and its call's destinations.
fn dests(block: &vir::BasicBlock) -> impl Iterator<Item = &vir::Place> {
    (block.stmts.iter())
        .filter_map(|s| match s {
            Stmt::Assign(p, _) => Some(p),
            _ => None,
        })
        .chain(match &block.term {
            Terminator::Call { dest: Some(p), .. } => Some(p),
            _ => None,
        })
}

/// Per local: outside every loop, its value reaches an integer addition, subtraction or
/// multiplication, directly or through copies and casts (an inlined call's result goes to the
/// call's destination first). That is the chain #4327's walk goes down; a loop's result that
/// only goes to a call, a comparison or a store is left alone (frozen, InstCombine moved the
/// `freeze` of a sum back into its vectorized loop: `bench/simd/kernels.velt`, +3.75%).
fn summed(function: &vir::Function, in_loop: &[bool], int: &impl Fn(u32) -> bool) -> Vec<bool> {
    let mut sum = vec![false; function.locals.len()];
    let mut copies: Vec<(usize, usize)> = Vec::new();
    let whole = |op: &Operand| match op {
        Operand::Copy(p) if p.proj.is_empty() && int(p.local.0) => Some(p.local.0 as usize),
        _ => None,
    };
    for (b, block) in function.blocks.iter().enumerate() {
        if in_loop[b] {
            continue;
        }
        for s in &block.stmts {
            match s {
                Stmt::Assign(_, Rvalue::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul, x, y)) => {
                    for l in [x, y].into_iter().filter_map(whole) {
                        sum[l] = true;
                    }
                }
                Stmt::Assign(p, Rvalue::Use(x) | Rvalue::Cast(x, _)) if p.proj.is_empty() => {
                    if let Some(l) = whole(x) {
                        copies.push((p.local.0 as usize, l));
                    }
                }
                _ => {}
            }
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for &(to, from) in &copies {
            if sum.get(to) == Some(&true) && !sum[from] {
                sum[from] = true;
                changed = true;
            }
        }
    }
    sum
}

/// The blocks a terminator goes to.
fn successors(t: &Terminator) -> Vec<usize> {
    let id = |b: &BlockId| b.0 as usize;
    match t {
        Terminator::Goto(b) => vec![id(b)],
        Terminator::Branch { then, els, .. } => vec![id(then), id(els)],
        Terminator::Switch { cases, default, .. } => (cases.iter().map(|(_, b)| id(b)))
            .chain(std::iter::once(id(default)))
            .collect(),
        Terminator::Call { next, unwind, .. } => std::iter::once(id(next))
            .chain(unwind.iter().map(id))
            .collect(),
        Terminator::Return(_) | Terminator::Unreachable => Vec::new(),
    }
}

/// Which of a function's candidate locals (integers whose address is not taken: their reads are
/// copies of the whole local, their writes assignments to it) are live where a block starts.
struct Live {
    /// Dense index per local; `usize::MAX` when not a candidate.
    index: Vec<usize>,
    words: usize,
    /// Per block, the live candidates at its start.
    start: Vec<Vec<u64>>,
}

impl Live {
    fn of(function: &vir::Function, succ: &[Vec<usize>], candidate: &impl Fn(u32) -> bool) -> Live {
        let mut index = vec![usize::MAX; function.locals.len()];
        let mut k = 0;
        for (l, slot) in index.iter_mut().enumerate() {
            if candidate(l as u32) {
                *slot = k;
                k += 1;
            }
        }
        let words = k.div_ceil(64).max(1);
        let n = function.blocks.len();
        // Per block: read before written (`uses`) and written (`defs`).
        let (mut uses, mut defs) = (vec![vec![0u64; words]; n], vec![vec![0u64; words]; n]);
        let of = |l: vir::Local| index.get(l.0 as usize).copied().unwrap_or(usize::MAX);
        for (b, block) in function.blocks.iter().enumerate() {
            let (u, d) = (&mut uses[b], &mut defs[b]);
            // Each statement's reads come before its write.
            let mut step = |reads: &[usize], write: Option<&vir::Place>| {
                for &i in reads {
                    if d[i / 64] & (1 << (i % 64)) == 0 {
                        u[i / 64] |= 1 << (i % 64);
                    }
                }
                if let Some(p) = write.filter(|p| p.proj.is_empty()) {
                    let i = of(p.local);
                    if i != usize::MAX {
                        d[i / 64] |= 1 << (i % 64);
                    }
                }
            };
            let candidates = |op: &Operand, into: &mut Vec<usize>| {
                if let Operand::Copy(p) = op {
                    let i = of(p.local);
                    if i != usize::MAX {
                        into.push(i);
                    }
                }
            };
            for s in &block.stmts {
                let mut reads = Vec::new();
                stmt_operands(s, &mut |op| candidates(op, &mut reads));
                let write = match s {
                    Stmt::Assign(p, _) => Some(p),
                    _ => None,
                };
                step(&reads, write);
            }
            let mut reads = Vec::new();
            term_operands(&block.term, &mut |op| candidates(op, &mut reads));
            let dest = match &block.term {
                Terminator::Call { dest: Some(p), .. } => Some(p),
                _ => None,
            };
            step(&reads, dest);
        }
        // Backward to a fixed point: live at start = uses | (live at end & !defs).
        let mut start = uses.clone();
        let mut changed = true;
        while changed {
            changed = false;
            for b in (0..n).rev() {
                for w in 0..words {
                    let end = succ[b]
                        .iter()
                        .filter(|&&s| s < n)
                        .fold(0, |a, &s| a | start[s][w]);
                    let new = uses[b][w] | (end & !defs[b][w]);
                    if new != start[b][w] {
                        start[b][w] = new;
                        changed = true;
                    }
                }
            }
        }
        Live {
            index,
            words,
            start,
        }
    }

    /// Whether candidate `local` is live where block `b` starts.
    fn at_start(&self, b: usize, local: u32) -> bool {
        let i = self
            .index
            .get(local as usize)
            .copied()
            .unwrap_or(usize::MAX);
        i != usize::MAX && i / 64 < self.words && self.start[b][i / 64] & (1 << (i % 64)) != 0
    }
}

/// Calls `read` with each operand statement `s` reads.
fn stmt_operands(s: &Stmt, read: &mut impl FnMut(&Operand)) {
    match s {
        Stmt::Assign(_, rv) => match rv {
            Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => read(a),
            Rvalue::Binary(_, a, b) => {
                read(a);
                read(b);
            }
            Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => ops.iter().for_each(read),
            Rvalue::AddrOf(_) => {}
        },
        Stmt::MemCopy { dst, src, .. } => [dst, src].into_iter().for_each(read),
        Stmt::MemCopyDyn { dst, src, len, .. } => [dst, src, len].into_iter().for_each(read),
        Stmt::MemSet { dst, byte, len } => [dst, byte, len].into_iter().for_each(read),
        Stmt::Nop => {}
    }
}

/// Calls `read` with each operand terminator `t` reads.
fn term_operands(t: &Terminator, read: &mut impl FnMut(&Operand)) {
    match t {
        Terminator::Branch { cond: a, .. }
        | Terminator::Switch { value: a, .. }
        | Terminator::Return(a) => read(a),
        Terminator::Call { callee, args, .. } => {
            if let Callee::Ptr(through) = callee {
                read(&through.target);
            }
            args.iter().for_each(read);
        }
        Terminator::Goto(_) | Terminator::Unreachable => {}
    }
}

/// Per local: its address is taken somewhere in `function`.
fn address_taken(function: &vir::Function) -> Vec<bool> {
    let mut taken = vec![false; function.locals.len()];
    for s in function.blocks.iter().flat_map(|b| &b.stmts) {
        if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
            if let Some(t) = taken.get_mut(p.local.0 as usize) {
                *t = true;
            }
        }
    }
    taken
}

/// Dominators of the blocks reachable from block 0 (Cooper, Harvey and Kennedy's iteration over
/// reverse postorder), with the dominator tree numbered for constant-time queries.
struct Dominators {
    preds: Vec<Vec<usize>>,
    /// Reverse postorder index per block; `usize::MAX` when unreachable.
    order: Vec<usize>,
    /// Preorder entry and exit numbers in the dominator tree.
    enter: Vec<usize>,
    exit: Vec<usize>,
}

impl Dominators {
    fn of(succ: &[Vec<usize>]) -> Dominators {
        let n = succ.len();
        let mut preds = vec![Vec::new(); n];
        for (b, ss) in succ.iter().enumerate() {
            for &s in ss {
                if s < n {
                    preds[s].push(b);
                }
            }
        }
        // Postorder by an explicit stack.
        let mut post = Vec::with_capacity(n);
        let mut seen = vec![false; n];
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(&mut (b, ref mut next)) = stack.last_mut() {
            match succ[b].get(*next) {
                Some(&s) => {
                    *next += 1;
                    if s < n && !seen[s] {
                        seen[s] = true;
                        stack.push((s, 0));
                    }
                }
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        let rpo: Vec<usize> = post.iter().rev().copied().collect();
        let mut order = vec![usize::MAX; n];
        for (i, &b) in rpo.iter().enumerate() {
            order[b] = i;
        }
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in rpo.iter().skip(1) {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    new = match new {
                        usize::MAX => p,
                        cur => {
                            let (mut x, mut y) = (cur, p);
                            while x != y {
                                while order[x] > order[y] {
                                    x = idom[x];
                                }
                                while order[y] > order[x] {
                                    y = idom[y];
                                }
                            }
                            x
                        }
                    };
                }
                if new != idom[b] {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        // Number the dominator tree.
        let mut kids = vec![Vec::new(); n];
        for &b in rpo.iter().skip(1) {
            kids[idom[b]].push(b);
        }
        let (mut enter, mut exit) = (vec![0; n], vec![0; n]);
        let mut clock = 0;
        let mut stack = vec![(0usize, 0usize)];
        enter[0] = clock;
        while let Some(&mut (b, ref mut next)) = stack.last_mut() {
            match kids[b].get(*next) {
                Some(&k) => {
                    *next += 1;
                    clock += 1;
                    enter[k] = clock;
                    stack.push((k, 0));
                }
                None => {
                    clock += 1;
                    exit[b] = clock;
                    stack.pop();
                }
            }
        }
        Dominators {
            preds,
            order,
            enter,
            exit,
        }
    }

    fn reached(&self, b: usize) -> bool {
        self.order[b] != usize::MAX
    }

    /// Whether `a` dominates `b` (both reachable).
    fn dominates(&self, a: usize, b: usize) -> bool {
        self.reached(a) && self.enter[a] <= self.enter[b] && self.exit[b] <= self.exit[a]
    }
}

#[cfg(test)]
mod tests;
