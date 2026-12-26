//! Which functions keep an address they were only lent: the contract [`Lives`] rests on
//! (docs/internals/contracts/README.md "Pointer arguments"), looked for in a whole program.
//!
//! A parameter is *lent* where some call passes it the address of a local kept in memory, or passes
//! on one that is lent. What is computed from it is followed through the function's registers and its
//! own locals; a store of it through a pointer is a finding. A call through a pointer may reach every
//! function whose address the program takes with that signature. The names of the compiler's and
//! the system's functions that are lent an address come with the findings, as their code isn't here to
//! look at; C functions a program declares don't, as `Lives` says nothing of what they are given.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::vir::{self, Callee, Const, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty};

/// What [`kept`] found, each sorted.
#[derive(Default, Debug, PartialEq)]
pub struct Kept {
    /// The symbols of the functions that store an address they were lent, with the parameter.
    pub functions: Vec<(String, usize)>,
    /// The symbols of the functions that put one into a local of their own whose address they lend.
    pub packed: Vec<(String, usize)>,
    /// The symbols of the externs that are lent one.
    pub externs: Vec<String>,
}

/// Bit `i`: computed from parameter `i`. Bit 63: from a local of the function itself.
type From = u64;
const OWN: From = 1 << 63;

struct Values<'a> {
    of: Vec<From>,
    function: &'a vir::Function,
}

impl Values<'_> {
    fn word(ty: Ty) -> bool {
        matches!(ty, Ty::Ptr | Ty::I64 | Ty::U64 | Ty::Agg(_))
    }

    fn derefs(p: &Place) -> bool {
        p.proj.iter().any(|x| matches!(x, Proj::Deref(_)))
    }

    /// What `op` is computed from: nothing, where it is read from memory.
    fn operand(&self, op: &Operand) -> From {
        match op {
            Operand::Copy(p) if !Self::derefs(p) => self.of[p.local.0 as usize],
            _ => 0,
        }
    }

    fn rvalue(&self, rv: &Rvalue) -> From {
        match rv {
            Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => self.operand(a),
            // How far apart two addresses are is no address.
            Rvalue::Binary(vir::BinOp::Sub, _, b) if self.operand(b) != 0 => 0,
            Rvalue::Binary(_, a, b) => self.operand(a) | self.operand(b),
            Rvalue::AddrOf(p) if matches!(p.proj.first(), Some(Proj::Deref(_))) => {
                match p.proj[1..].iter().any(|x| matches!(x, Proj::Deref(_))) {
                    true => 0,
                    false => self.of[p.local.0 as usize],
                }
            }
            Rvalue::AddrOf(p) if Self::derefs(p) => 0,
            Rvalue::AddrOf(_) => OWN,
            Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                ops.iter().fold(0, |x, o| x | self.operand(o))
            }
        }
    }

    fn give(&mut self, dest: &Place, from: From) -> bool {
        let l = dest.local.0 as usize;
        if Self::derefs(dest) || !Self::word(self.function.locals[l].ty) {
            return false;
        }
        let before = self.of[l];
        self.of[l] |= from;
        self.of[l] != before
    }
}

/// The values of `f`'s locals, with the parameters `lent`.
fn values<'a>(
    program: &vir::Program,
    f: &'a vir::Function,
    lent: From,
    back: &dyn Fn(&Callee) -> From,
) -> Values<'a> {
    let mut v = Values {
        of: vec![0; f.locals.len()],
        function: f,
    };
    for i in 0..f.params.len().min(63) {
        v.of[i] = lent & (1 << i);
    }
    loop {
        let mut changed = false;
        for b in &f.blocks {
            for s in &b.stmts {
                if let Stmt::Assign(dest, rv) = s {
                    let from = v.rvalue(rv);
                    changed |= v.give(dest, from);
                }
            }
            if let Terminator::Call { callee, args, dest: Some(dest), .. } = &b.term {
                let ret = match callee {
                    Callee::Func(id) => program.funcs[id.0 as usize].ret,
                    Callee::Extern(id) => program.externs[id.0 as usize].ret,
                    Callee::Ptr { ret, .. } => *ret,
                };
                if ret == Ty::Ptr {
                    let carries = back(callee);
                    let from = (args.iter().enumerate().take(63))
                        .filter(|(i, _)| carries & (1 << i) != 0)
                        .fold(0, |x, (_, a)| x | v.operand(a));
                    changed |= v.give(dest, from);
                }
            }
        }
        if !changed {
            return v;
        }
    }
}

/// The functions of `program` that keep an address they were lent, and the externs lent one.
pub fn kept(program: &vir::Program) -> Kept {
    let by_signature = taken(program);
    // Which parameters a function's `Ptr` result may be computed from.
    let mut back: Vec<From> = vec![0; program.funcs.len()];
    let carried = |back: &[From], c: &Callee| match c {
        Callee::Func(id) => back[id.0 as usize],
        Callee::Extern(_) => !OWN,
        Callee::Ptr { params, ret, .. } => (by_signature.get(&(params.clone(), *ret)).into_iter().flatten())
            .fold(0, |x, g| x | back[*g]),
    };
    loop {
        let mut changed = false;
        for (i, f) in program.funcs.iter().enumerate().filter(|(_, f)| f.ret == Ty::Ptr) {
            let v = values(program, f, !OWN, &|c| carried(&back, c));
            let now = (f.blocks.iter()).fold(back[i], |x, b| match &b.term {
                Terminator::Return(op) => x | v.operand(op) & !OWN,
                _ => x,
            });
            changed |= now != back[i];
            back[i] = now;
        }
        if !changed { break; }
    }
    let mut lent: Vec<From> = vec![0; program.funcs.len()];
    let mut externs: FxHashSet<u32> = FxHashSet::default();
    let mut found: FxHashSet<(usize, usize)> = FxHashSet::default();
    let mut packed: FxHashSet<(usize, usize)> = FxHashSet::default();
    let mut via: FxHashMap<(usize, usize), (usize, From)> = FxHashMap::default();
    let mut todo: Vec<usize> = (0..program.funcs.len()).collect();
    let mut queued = vec![true; program.funcs.len()];
    while let Some(fi) = todo.pop() {
        queued[fi] = false;
        let f = &program.funcs[fi];
        let v = values(program, f, lent[fi], &|c| carried(&back, c));
        let mut own: Vec<Vec<u32>> = vec![vec![]; f.locals.len()];
        for b in &f.blocks {
            for s in &b.stmts {
                if let Stmt::Assign(d, Rvalue::AddrOf(p)) = s {
                    if !Values::derefs(p) && d.proj.is_empty() { own[d.local.0 as usize].push(p.local.0); }
                }
            }
        }
        let mut store = |from: From| {
            for i in 0..f.params.len().min(63) {
                if from & (1 << i) != 0 {
                    found.insert((fi, i));
                }
            }
        };
        for b in &f.blocks {
            let Terminator::Call { args, .. } = &b.term else { continue };
            for a in args {
                if let Operand::Copy(p) = a {
                    for x in &own[p.local.0 as usize] {
                        let from = v.of[*x as usize];
                        for i in 0..f.params.len().min(63) {
                            if from & (1 << i) != 0 { packed.insert((fi, i)); }
                        }
                    }
                }
            }
        }
        let mut lend = |g: usize, args: &[Operand]| {
            let mut now = lent[g];
            for (i, a) in args.iter().enumerate().take(63) {
                if v.operand(a) != 0 {
                    if now & (1 << i) == 0 { via.insert((g, i), (fi, v.operand(a))); }
                    now |= 1 << i;
                }
            }
            if now != lent[g] {
                lent[g] = now;
                if !std::mem::replace(&mut queued[g], true) {
                    todo.push(g);
                }
            }
        };
        for b in &f.blocks {
            for s in &b.stmts {
                if let Stmt::Assign(dest, rv) = s {
                    if Values::derefs(dest) {
                        store(v.rvalue(rv));
                    }
                }
            }
            let Terminator::Call { callee, args, .. } = &b.term else {
                continue;
            };
            match callee {
                Callee::Func(id) => lend(id.0 as usize, args),
                Callee::Ptr { params, ret, .. } => {
                    for g in by_signature.get(&(params.clone(), *ret)).into_iter().flatten() {
                        lend(*g, args);
                    }
                }
                Callee::Extern(id) if program.externs[id.0 as usize].symbol.starts_with("velt_atomic_") => {
                    args.iter().skip(1).for_each(|a| store(v.operand(a)));
                }
                Callee::Extern(id) => {
                    if program.externs[id.0 as usize].c_decl.is_none()
                        && args.iter().any(|a| v.operand(a) != 0)
                    {
                        externs.insert(id.0);
                    }
                }
            }
        }
    }
    let mut out = Kept {
        functions: (found.into_iter())
            .map(|(f, i)| {
                let (mut t, mut at) = (program.funcs[f].symbol.clone(), (f, i));
                for _ in 0..12 {
                    let Some((g, from)) = via.get(&at) else { break };
                    t += &format!(" <- {}", program.funcs[*g].symbol);
                    if from & OWN != 0 { t += " OWN"; break; }
                    at = (*g, from.trailing_zeros() as usize);
                }
                (t, i)
            })
            .collect(),
        packed: (packed.into_iter())
            .map(|(f, i)| (program.funcs[f].symbol.clone(), i))
            .collect(),
        externs: (externs.into_iter())
            .map(|e| program.externs[e as usize].symbol.clone())
            .collect(),
    };
    out.functions.sort();
    out.packed.sort();
    out.externs.sort();
    out
}

/// The functions whose address the program takes, by signature.
fn taken(program: &vir::Program) -> FxHashMap<(Vec<Ty>, Ty), Vec<usize>> {
    let mut ids: FxHashSet<usize> = FxHashSet::default();
    let mut note = |c: &Operand| {
        if let Operand::Const(Const::Func(id), _) = c {
            ids.insert(id.0 as usize);
        }
    };
    for b in program.funcs.iter().flat_map(|f| &f.blocks) {
        for s in &b.stmts {
            match s {
                Stmt::Assign(_, rv) => match rv {
                    Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => note(a),
                    Rvalue::Binary(_, a, b) => [a, b].into_iter().for_each(&mut note),
                    Rvalue::Aggregate(_, o) | Rvalue::Intrinsic(_, o) => o.iter().for_each(&mut note),
                    Rvalue::AddrOf(_) => {}
                },
                _ => {}
            }
        }
        if let Terminator::Call { args, .. } = &b.term {
            args.iter().for_each(&mut note);
        }
    }
    for c in program.statics.iter().flat_map(|s| &s.relocs) {
        if let Const::Func(id) = &c.1 {
            ids.insert(id.0 as usize);
        }
    }
    let mut out: FxHashMap<(Vec<Ty>, Ty), Vec<usize>> = FxHashMap::default();
    for i in ids {
        let f = &program.funcs[i];
        out.entry((f.params.clone(), f.ret)).or_default().push(i);
    }
    out
}
