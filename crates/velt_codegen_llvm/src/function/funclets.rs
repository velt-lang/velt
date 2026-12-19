//! Cleanup pads on Windows x64 (`velt_vir::eh::Catching::Seh`; vir.rs invariant 14, design
//! "Cleanup in unwound frames"). The Itanium unwinder enters a pad through a `landingpad` and the
//! pad's blocks are ordinary code; Windows' structured exceptions run a pad as a funclet, a
//! `cleanuppad` under `__C_specific_handler` (a termination handler, run while the frames
//! above the `catchPanic` unwind), whose blocks belong to it alone, whose calls name it
//! (`[ "funclet"(token %…) ]`: WinEHPrepare turns a call without it into `unreachable`), and
//! which leaves by one `cleanupret` destination: the caller, or another funclet.
//!
//! VIR shares a pad's blocks between pads (lower/cleanup.rs: the calls in one ownership state
//! share a pad, a new temporary adds one link that jumps to the shared rest; a drop function's
//! pads run into each other), so a block may be reached from several pads. Such a block starts a
//! funclet of its own (a chain point), and a funclet that reaches it alone, and nothing else
//! outside its blocks, ends with `cleanupret … unwind label` it, as clang chains the cleanups of
//! nested scopes. A funclet that leaves for two places (two chain points, or one and the
//! resume) instead takes its own copy of every block it reaches up to the resume. The pads'
//! blocks are emitted as the funclets' (`bbN.fE`, after the function's other blocks); a funclet's
//! entry is a block `cpE` with the `cleanuppad` alone, and its one way out a block `ret.fE`
//! with the `cleanupret`, which `velt_eh_resume` and the jumps out of the funclet go to.
//!
//! A call inside a pad has no unwind edge (a panic during a cleanup aborts: unwinding.md "A panic
//! during a cleanup"); one that had would be a plain call there.

use std::cell::Cell;

use velt_vir::vir::{self, Callee, Terminator};

use super::Emitter;
use crate::CodegenResult;

/// The personality of a function with funclets.
const PERSONALITY: &str = "@__C_specific_handler";

/// One funclet.
struct Funclet {
    /// Its first block.
    entry: u32,
    /// The blocks emitted as its own, ascending.
    blocks: Vec<u32>,
    /// Per block of the function: one of `blocks`.
    has: Vec<bool>,
    /// Where it unwinds to when it ends: another funclet's entry, or the caller (`None`).
    unwind: Option<u32>,
    /// Whether its code jumps to `ret.fE` (`Emitter::leave_funclet`).
    leaves: Cell<bool>,
}

/// The funclets of one function.
pub(super) struct Funclets {
    /// Per block: reached from the function's entry without an unwind.
    normal: Vec<bool>,
    funclets: Vec<Funclet>,
}

/// The blocks a terminator goes to in normal flow (not its unwind edge; nothing after
/// `velt_eh_resume`, whose emitted code doesn't jump to its `next`).
fn successors(program: &vir::Program, t: &Terminator) -> Vec<usize> {
    let id = |b: &vir::BlockId| b.0 as usize;
    match t {
        _ if calls_resume(program, t) => Vec::new(),
        Terminator::Goto(b) => vec![id(b)],
        Terminator::Branch { then, els, .. } => vec![id(then), id(els)],
        Terminator::Switch { cases, default, .. } => (cases.iter().map(|(_, b)| id(b)))
            .chain(std::iter::once(id(default)))
            .collect(),
        Terminator::Call { next, .. } => vec![id(next)],
        Terminator::Return(_) | Terminator::Unreachable => Vec::new(),
    }
}

/// Whether `t` calls `velt_eh_resume`.
pub(super) fn calls_resume(program: &vir::Program, t: &Terminator) -> bool {
    let Terminator::Call {
        callee: Callee::Extern(id),
        ..
    } = t
    else {
        return false;
    };
    (program.externs.get(id.0 as usize)).is_some_and(|e| velt_vir::eh::is_resume(&e.symbol))
}

/// The blocks reached from `from` (itself included) without passing a block `stop` says, each
/// once.
fn reach(
    program: &vir::Program,
    function: &vir::Function,
    from: usize,
    stop: impl Fn(usize) -> bool,
) -> CodegenResult<Vec<bool>> {
    let n = function.blocks.len();
    let mut seen = vec![false; n];
    let mut work = vec![from];
    while let Some(b) = work.pop() {
        if b >= n {
            bail!("unknown block bb{b}");
        }
        if std::mem::replace(&mut seen[b], true) {
            continue;
        }
        let next = successors(program, &function.blocks[b].term);
        work.extend(next.into_iter().filter(|&s| !stop(s)));
    }
    Ok(seen)
}

impl Funclets {
    /// The funclets of `function`, which has unwind edges.
    pub(super) fn of(program: &vir::Program, function: &vir::Function) -> CodegenResult<Funclets> {
        let n = function.blocks.len();
        let normal = reach(program, function, 0, |_| false)?;
        // The pads: where the calls of the function's own code unwind to.
        let mut chain = vec![false; n];
        for (b, block) in function.blocks.iter().enumerate() {
            if let (
                true,
                Terminator::Call {
                    unwind: Some(p), ..
                },
            ) = (normal[b], &block.term)
            {
                match chain.get_mut(p.0 as usize) {
                    Some(c) => *c = true,
                    None => bail!("unknown pad block bb{}", p.0),
                }
            }
        }
        // A block that only resumes ends a chain; it is no funclet's (unless it is a pad).
        let exit: Vec<bool> = (function.blocks.iter().zip(&chain))
            .map(|(b, &c)| !c && b.stmts.is_empty() && calls_resume(program, &b.term))
            .collect();
        // Each funclet owns the blocks its entry reaches without passing another entry or an
        // exit; a block two funclets reach becomes the entry of one of its own, and the walk
        // starts over.
        let (owned, ends) = loop {
            let mut owner: Vec<Option<usize>> = vec![None; n];
            let mut ends: Vec<Vec<Option<u32>>> = vec![Vec::new(); n];
            let mut shared = None;
            'walk: for e in (0..n).filter(|&e| chain[e]) {
                let mut work = vec![e];
                owner[e] = Some(e);
                while let Some(b) = work.pop() {
                    if calls_resume(program, &function.blocks[b].term) {
                        ends[e].push(None);
                    }
                    for s in successors(program, &function.blocks[b].term) {
                        if s >= n {
                            bail!("unknown block bb{s}");
                        }
                        if exit[s] {
                            ends[e].push(None);
                            continue;
                        }
                        if chain[s] {
                            if s != e {
                                ends[e].push(Some(s as u32));
                            }
                            continue;
                        }
                        match owner[s] {
                            None => {
                                owner[s] = Some(e);
                                work.push(s);
                            }
                            Some(o) if o == e => {}
                            Some(_) => {
                                shared = Some(s);
                                break 'walk;
                            }
                        }
                    }
                }
            }
            match shared {
                Some(s) => chain[s] = true,
                None => break (owner, ends),
            }
        };
        // A pad's blocks are reached only through unwind edges: code reaching them otherwise
        // would run inside a funclet without having entered it.
        if let Some(b) = (0..n).find(|&b| normal[b] && (owned[b].is_some() || exit[b])) {
            bail!("ICE: block bb{b} of a cleanup pad is reached without an unwind");
        }
        let mut funclets = Vec::new();
        for e in (0..n).filter(|&e| chain[e]) {
            let mut out = ends[e].clone();
            out.sort_unstable();
            out.dedup();
            let (has, unwind) = match out.as_slice() {
                // One way out (or none): the blocks it owns, chained to the next funclet.
                [] | [_] => {
                    let has: Vec<bool> = owned.iter().map(|&o| o == Some(e)).collect();
                    (has, out.first().copied().flatten())
                }
                // Several: a copy of everything it reaches, up to the resume.
                _ => (reach(program, function, e, |s| exit[s])?, None),
            };
            let blocks = (0..n).filter(|&b| has[b]).map(|b| b as u32).collect();
            funclets.push(Funclet {
                entry: e as u32,
                blocks,
                has,
                unwind,
                leaves: Cell::new(false),
            });
        }
        Ok(Funclets { normal, funclets })
    }

    /// Whether block `b` is the function's own code (not a pad's, nor dead).
    pub(super) fn is_normal(&self, b: usize) -> bool {
        self.normal.get(b).copied().unwrap_or(false)
    }

    /// How many funclets there are.
    pub(super) fn count(&self) -> usize {
        self.funclets.len()
    }

    /// The label a jump from funclet `from` (an index) to block `to` names: its copy of `to`, or
    /// where `to` is not one of its blocks, its way out.
    pub(super) fn target(&self, from: Option<usize>, to: u32) -> Option<String> {
        let f = &self.funclets[from?];
        Some(match f.has.get(to as usize).copied().unwrap_or(false) {
            true => format!("%bb{to}.f{}", f.entry),
            false => {
                f.leaves.set(true);
                format!("%ret.f{}", f.entry)
            }
        })
    }
}

/// The token of the funclet entered at block `e`.
fn token(e: u32) -> String {
    format!("%velt.cp{e}")
}

impl Emitter<'_> {
    /// Start funclet `f` (an index): its `cleanuppad`, then the blocks to emit as its own,
    /// with their labels.
    pub(super) fn enter_funclet(&mut self, f: usize) -> Vec<(usize, String)> {
        let Some(fs) = &self.funclets else {
            return Vec::new();
        };
        let funclet = &fs.funclets[f];
        let e = funclet.entry;
        let blocks: Vec<(usize, String)> = (funclet.blocks.iter())
            .map(|&b| (b as usize, format!("bb{b}.f{e}")))
            .collect();
        self.funclet = None;
        self.set_location(None);
        self.label(&format!("cp{e}"));
        self.line(format_args!("{} = cleanuppad within none []", token(e)));
        self.line(format_args!("br label %bb{e}.f{e}"));
        self.funclet = Some(f);
        blocks
    }

    /// `[ "funclet"(token …) ]` after the call written into the body from `start` on, in a
    /// funclet (before the line's location, which `end_line` writes).
    pub(super) fn name_funclet(&mut self, start: usize) {
        let Some(e) = (self.funclet).and_then(|f| Some(self.funclets.as_ref()?.funclets[f].entry))
        else {
            return;
        };
        let text = &self.body[start..];
        let call = ["call ", "tail call ", "notail call "]
            .iter()
            .any(|p| text.starts_with(p));
        if call {
            let _ = std::fmt::Write::write_fmt(
                &mut self.body,
                format_args!(" [ \"funclet\"(token {}) ]", token(e)),
            );
        }
    }

    /// The end of a pad's chain (`velt_eh_resume`): the funclet's way out (to the caller), or
    /// `unreachable` outside one.
    pub(super) fn funclet_resume(&mut self) {
        let out = (self.funclets.as_ref()).and_then(|fs| fs.target(self.funclet, u32::MAX));
        match out {
            Some(label) => self.line(format_args!("br label {label}")),
            None => self.line("unreachable"),
        }
    }

    /// The funclets' ways out, after their blocks, and ` personality …` for the function's
    /// `define` line; empty without funclets.
    pub(super) fn finish_funclets(&mut self) -> String {
        let Some(fs) = self.funclets.take() else {
            return String::new();
        };
        self.funclet = None;
        self.set_location(None);
        for f in fs.funclets.iter().filter(|f| f.leaves.get()) {
            let e = f.entry;
            self.label(&format!("ret.f{e}"));
            let unwind = match f.unwind {
                Some(to) => format!("label %cp{to}"),
                None => "to caller".to_string(),
            };
            self.line(format_args!("cleanupret from {} unwind {unwind}", token(e)));
        }
        self.intrinsics
            .need(format!("declare i32 {PERSONALITY}(...)"));
        format!(" personality ptr {PERSONALITY}")
    }
}
