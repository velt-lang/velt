//! Read-only pointer parameters: a `Ptr` param that the function only dereferences to *read*
//! (never writes through, never reassigns, never lets escape) — except that it may pass the
//! pointer unchanged to another function's read-only param. Computed as a greatest fixpoint
//! over the whole program so recursive chains (`introsort` passing `less` to itself) qualify.
//!
//! A caller that hands `&a` only to read-only params knows that nothing writes `a` during
//! those calls, so facts about `a`'s memory hold inside the callees too.
//!
//! Every check scans a body once for a whole set of pointer locals (all params of a function,
//! all address-holding locals of an aggregate), so large functions with many candidates stay
//! linear (checking each candidate with its own scan was quadratic in `main`-sized bodies).

use rustc_hash::FxHashMap;

use velt_vir::vir::{
    Callee, FuncId, Function, Local, Operand, Place, Program, Proj, Rvalue, Stmt, Terminator, Ty,
};

use crate::away::Away;
use crate::visit::{stmt_operands, term_operands};

/// `params[f][i]`: whether param `i` of function `f` is read-only.
pub(crate) struct ReadOnly {
    params: Vec<Vec<bool>>,
}

/// What a body does with its pointer params, whatever its callees do with those they are given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reads {
    /// The params it does more with than read through them.
    otherwise: Vec<u32>,
    /// Of the others, those it hands on: the function called, the argument's index, the param.
    handed: Vec<(FuncId, u32, u32)>,
}

impl Reads {
    pub(crate) fn of(func: &Function) -> Reads {
        let candidates: Vec<Local> = (0..func.params.len())
            .filter(|&pi| func.params[pi] == Ty::Ptr)
            .map(|pi| Local(pi as u32))
            .collect();
        if candidates.is_empty() || func.blocks.is_empty() {
            return Reads::default();
        }
        let mut handed = vec![];
        let ok = scan(func, &candidates, false, |callee, i, p| match callee {
            Callee::Func(id) => {
                handed.push((*id, i as u32, p.0));
                true
            }
            _ => false,
        });
        let failed = candidates.iter().zip(ok).filter(|(_, ok)| !ok);
        let otherwise: Vec<u32> = failed.map(|(p, _)| p.0).collect();
        handed.retain(|(_, _, p)| !otherwise.contains(p));
        Reads { otherwise, handed }
    }
}

impl ReadOnly {
    /// Analyze the whole program.
    pub fn of(program: &Program, away: &Away) -> ReadOnly {
        let mut ro = ReadOnly {
            params: program
                .funcs
                .iter()
                // A declaration (an `Import` without a body, vir.rs invariant 11) may do anything
                // with what it is given: none of its params is read-only.
                .map(|f| {
                    let body = f.has_body();
                    f.params.iter().map(|&t| t == Ty::Ptr && body).collect()
                })
                .collect(),
        };
        // Each body is scanned once. A param the body itself uses otherwise is not read-only,
        // and neither is one handed to a param that is not: from each, to the params handed on
        // to it.
        let mut handed: FxHashMap<(usize, usize), Vec<(usize, usize)>> = FxHashMap::default();
        let mut work: Vec<(usize, usize)> = vec![];
        for (fi, func) in program.funcs.iter().enumerate() {
            if !ro.params[fi].contains(&true) {
                continue;
            }
            let reads = away.reads(fi, func);
            for &p in &reads.otherwise {
                ro.params[fi][p as usize] = false;
                work.push((fi, p as usize));
            }
            for &(callee, i, p) in &reads.handed {
                handed
                    .entry((callee.0 as usize, i as usize))
                    .or_default()
                    .push((fi, p as usize));
            }
        }
        // One handed to no pointer param of a function with a body.
        let to: Vec<(usize, usize)> = handed.keys().copied().collect();
        work.extend(to.into_iter().filter(|&(f, i)| !ro.get(f, i)));
        while let Some(param) = work.pop() {
            for (fi, pi) in handed.remove(&param).into_iter().flatten() {
                if std::mem::replace(&mut ro.params[fi][pi], false) {
                    work.push((fi, pi));
                }
            }
        }
        ro
    }

    /// Whether param `index` of function `func` is read-only.
    pub fn get(&self, func: usize, index: usize) -> bool {
        self.params
            .get(func)
            .and_then(|ps| ps.get(index))
            .copied()
            .unwrap_or(false)
    }

    /// Whether `op`, passed as argument `index` to `callee`, stays read-only there.
    pub fn arg_is_read_only(&self, callee: &Callee, index: usize) -> bool {
        matches!(callee, Callee::Func(id) if self.get(id.0 as usize, index))
    }

    /// Per candidate pointer local of `func`: whether every use of it only reads through it
    /// (or passes it to read-only params). With `own_def`, whole assignments `p = …` are
    /// allowed (the caller checks that `p` has the single definition it expects).
    pub fn read_only_locals(
        &self,
        func: &Function,
        candidates: &[Local],
        own_def: bool,
    ) -> Vec<bool> {
        scan(func, candidates, own_def, |callee, i, _| {
            self.arg_is_read_only(callee, i)
        })
    }
}

/// `read_only_locals`, with `handed` deciding whether a candidate given as an argument (the
/// callee, the argument's index, the candidate) stays read-only.
fn scan(
    func: &Function,
    candidates: &[Local],
    own_def: bool,
    mut handed: impl FnMut(&Callee, usize, Local) -> bool,
) -> Vec<bool> {
    let mut scan = Scan::new(func.locals.len(), candidates);
    for b in &func.blocks {
        if scan.left == 0 {
            break;
        }
        for s in &b.stmts {
            scan.stmt(s, own_def);
        }
        scan.term(&mut handed, &b.term);
    }
    candidates.iter().map(|&p| !scan.failed(p)).collect()
}

/// One pass over a body, recording which candidate locals were used in a non-read-only way.
struct Scan {
    /// Per local: `Some(false)` for a candidate still read-only, `Some(true)` once it fails.
    state: Vec<Option<bool>>,
    /// How many candidates have not failed.
    left: usize,
}

impl Scan {
    fn new(locals: usize, candidates: &[Local]) -> Scan {
        let mut state = vec![None; locals];
        let mut left = 0;
        for p in candidates {
            if let Some(s) = state.get_mut(p.0 as usize) {
                left += usize::from(s.is_none());
                *s = Some(false);
            }
        }
        Scan { state, left }
    }

    fn is_candidate(&self, l: Local) -> bool {
        self.state.get(l.0 as usize).is_some_and(|s| s.is_some())
    }

    fn fail(&mut self, l: Local) {
        if let Some(s @ Some(false)) = self.state.get_mut(l.0 as usize) {
            *s = Some(true);
            self.left -= 1;
        }
    }

    fn failed(&self, l: Local) -> bool {
        self.state.get(l.0 as usize) != Some(&Some(false))
    }

    /// An operand mentioning a candidate must only read memory through it.
    fn read(&mut self, op: &Operand) {
        if let Operand::Copy(place) = op {
            if self.is_candidate(place.local) && !derefs_first(place) {
                self.fail(place.local);
            }
        }
    }

    fn stmt(&mut self, s: &Stmt, own_def: bool) {
        stmt_operands(s, &mut |op| self.read(op));
        match s {
            Stmt::Assign(dst, rv) => {
                if let Rvalue::AddrOf(q) = rv {
                    self.fail(q.local);
                }
                if !(own_def && dst.proj.is_empty()) {
                    self.fail(dst.local);
                }
            }
            // The destination pointers of memory statements are writes.
            Stmt::MemCopy { dst, .. } | Stmt::MemCopyDyn { dst, .. } | Stmt::MemSet { dst, .. } => {
                if let Operand::Copy(q) = dst {
                    self.fail(q.local);
                }
            }
            Stmt::Nop => {}
        }
    }

    fn term(&mut self, handed: &mut impl FnMut(&Callee, usize, Local) -> bool, t: &Terminator) {
        let Terminator::Call {
            callee, args, dest, ..
        } = t
        else {
            term_operands(t, &mut |op| self.read(op));
            return;
        };
        if let Some(d) = dest {
            self.fail(d.local);
        }
        for (i, a) in args.iter().enumerate() {
            if let Operand::Copy(place) = a {
                let l = place.local;
                if place.proj.is_empty() && self.is_candidate(l) && !handed(callee, i, l) {
                    self.fail(l);
                }
            }
        }
        if let Callee::Ptr(through) = callee {
            self.read(&through.target);
        }
    }
}

/// `op` is exactly the value of local `p`.
pub(crate) fn is_bare(op: &Operand, p: Local) -> bool {
    matches!(op, Operand::Copy(place) if place.local == p && place.proj.is_empty())
}

/// The place starts by dereferencing its local (so the local is used as a pointer only).
pub(crate) fn derefs_first(place: &Place) -> bool {
    matches!(place.proj.first(), Some(Proj::Deref(_)))
}
