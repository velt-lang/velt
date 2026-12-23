//! Which elements of the buffers a marked function reads and writes at the number of its run, itself
//! and through the functions it calls. An array read or written there needs an element for each run
//! (`GpuParam.perRun`). In a function that is split at its loop ([`super::split`]) every write has to
//! be there, and every read of an array that is written: a turn of the loop would see what an
//! earlier one wrote.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use super::{Builder, Frame, Reported, R};
use crate::gpu::ir::{Array, Buffer, Expr, FuncId, VarId};

/// An element that is read or written.
#[derive(Clone, Debug)]
struct Access {
    buffer: Buffer,
    /// The variable the index is equal to.
    at: Option<VarId>,
    written: bool,
    span: Span,
}

/// What one function of the program touches, in the order of `ir::Program::funcs`.
#[derive(Clone, Debug, Default)]
pub(super) struct Touched {
    accesses: Vec<Access>,
    /// The functions it calls: with what, and where.
    calls: Vec<(FuncId, Vec<Option<VarId>>, Span)>,
}

/// A walk from the marked function.
#[derive(Default)]
struct Walk {
    seen: FxHashSet<(FuncId, Vec<bool>)>,
    own: FxHashSet<u32>,
    written: FxHashSet<u32>,
    /// The name of the loop variable: tell what isn't the run's own.
    tell: Option<String>,
    bad: bool,
}

impl Builder<'_, '_> {
    /// The variable `e` is equal to; one that is assigned again may not stay so.
    pub(super) fn same_as(&self, e: &Expr) -> Option<VarId> {
        match e {
            Expr::Var(v) if !self.f.vars[v.0].mutable => Some(self.f.same[v.0]),
            Expr::Convert(ty, x) if ty.is_int() && self.expr_ty(x).is_int() => self.same_as(x),
            _ => None,
        }
    }

    /// Notes that the element of `array` at `index` is read, or `written`.
    pub(super) fn touch(&mut self, array: Array, index: &Expr, written: bool, span: Span) {
        if let Array::Buffer(buffer) = array {
            let at = self.same_as(index);
            self.f.touched.accesses.push(Access {
                buffer,
                at,
                written,
                span,
            });
        }
    }

    pub(super) fn touch_call(&mut self, f: FuncId, args: &[Expr], span: Span) {
        let args = args.iter().map(|a| self.same_as(a)).collect();
        self.f.touched.calls.push((f, args, span));
    }

    /// The buffers the marked function `func` reads or writes at `run`; with the name of its loop
    /// variable, an error for each element of another run it writes, or may see written.
    pub(super) fn own(
        &mut self,
        root: Frame,
        func: FuncId,
        run: VarId,
        name: Option<String>,
    ) -> R<Vec<u32>> {
        let params = self.program.funcs[func.0].params;
        let runs: Vec<bool> = (0..params).map(|k| k == run.0).collect();
        let mut w = Walk::default();
        self.frames.push(root);
        self.walk(func, runs.clone(), &mut w);
        if name.is_some() {
            w.tell = name;
            w.seen.clear();
            self.walk(func, runs, &mut w);
        }
        self.frames.pop();
        if w.bad {
            return Err(Reported);
        }
        let mut own: Vec<u32> = w.own.into_iter().collect();
        own.sort_unstable();
        Ok(own)
    }

    /// `runs`: which parameters of `func` are the number of the run.
    fn walk(&mut self, func: FuncId, runs: Vec<bool>, w: &mut Walk) {
        if !w.seen.insert((func, runs.clone())) {
            return;
        }
        let touched = self.touched[func.0].clone();
        let is_run = |at: Option<VarId>| at.is_some_and(|v| runs.get(v.0) == Some(&true));
        for a in &touched.accesses {
            let param = a.buffer.param;
            match is_run(a.at) {
                true => {
                    w.own.insert(param);
                }
                false if a.written || w.written.contains(&param) => {
                    if let Some(name) = &w.tell {
                        self.not_own(a, name);
                        w.bad = true;
                    }
                }
                false => {}
            }
            if a.written {
                w.written.insert(param);
            }
        }
        for (f, args, span) in &touched.calls {
            let info = &self.program.funcs[f.0];
            self.frames.push(Frame {
                def: self.frames[0].def,
                name: info.name.clone(),
                call: *span,
                is_std: false,
            });
            self.walk(*f, args.iter().map(|a| is_run(*a)).collect(), w);
            self.frames.pop();
        }
    }

    fn not_own(&mut self, a: &Access, run: &str) {
        let root = self.cx.fn_info(a.buffer.root);
        let array = (root.params.get(a.buffer.param as usize)).map_or("", |p| p.name.as_str());
        let (msg, note) = match a.written {
            true => (
                format!("this writes `{array}` at another place than `{run}`, so the loop can't be split into runs for the graphics card"),
                format!("its turns run there at once: each writes only its own element, `{array}[{run}]`; for anything else number the runs yourself, with a parameter `@index {run}: u32`"),
            ),
            false => (
                format!("this reads `{array}`, which the loop writes, at another place than `{run}`, so the loop can't be split into runs for the graphics card"),
                "on the processor it sees what an earlier turn wrote, and there the turns run at once: write to another array than the one that is read".into(),
            ),
        };
        let mut d = Diagnostic::error(msg, a.span);
        if let [_, first, ..] = &self.frames[..] {
            d = d.with_label(first.call, "in this call");
        }
        self.tell(d.with_note(note));
    }
}
