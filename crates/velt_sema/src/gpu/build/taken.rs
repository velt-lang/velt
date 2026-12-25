//! `atomicAdd(born, 0, 1)`: adds to a number that others add to at once, and gives the one before. No
//! two runs get the same, so in a function that is split at its loop ([`super::split`]) `out[slot]`
//! is the turn's own element, as `out[i]` is ([`super::own`]), where that can be seen: 1 is added, to
//! an element that is the same in every run, and nothing else changes it.

use velt_common::{std_item, Diagnostic, Span};

use super::shared::{AllUses, Does, Group};
use super::{Builder, Frame, Val, R};
use crate::gpu::ir::{Array, Buffer, Expr, FuncId, Lit, StmtKind, Ty};
use crate::hir::{self, DefId};

/// What `atomicAdd` was called with.
#[derive(Clone, Debug)]
pub(super) struct Take {
    buffer: Buffer,
    /// The element, where it is the same in every run.
    elem: Option<u32>,
    /// It adds 1.
    one: bool,
}

/// Something that is done with an element of an array.
#[derive(Clone, Debug)]
pub(super) struct Change {
    param: u32,
    elem: Option<u32>,
    does: Does,
    span: Span,
}

impl Take {
    /// What else may change the number.
    fn changed<'c>(&self, all: &'c [Change]) -> Option<&'c Change> {
        all.iter().find(|c| {
            let same = c.elem.is_none() || self.elem.is_none() || c.elem == self.elem;
            c.param == self.buffer.param && same && c.does != Does::Take { one: true }
        })
    }

    /// The parameter and the element whose numbers no two runs get.
    pub(super) fn own(&self, all: &[Change]) -> Result<(u32, u32), ()> {
        let elem = self
            .elem
            .filter(|_| self.one && self.changed(all).is_none());
        elem.map(|e| (self.buffer.param, e)).ok_or(())
    }
}

impl Builder<'_, '_> {
    /// A call of velt/gpu's `atomicAdd`: `None` when `d` is another function.
    pub(super) fn atomic_add(
        &mut self,
        d: DefId,
        args: &[hir::Expr],
        span: Span,
    ) -> Option<R<Val>> {
        let name = self.cx.try_fn(d).map(|f| f.name.as_str());
        (name == Some(std_item!(gpu_atomic_add, "atomicAdd"))).then(|| self.take(d, args, span))
    }

    fn take(&mut self, d: DefId, args: &[hir::Expr], span: Span) -> R<Val> {
        let [xs, rest @ ..] = args else {
            return Err(super::Reported);
        };
        let buffer = match self.array(xs)? {
            Array::Buffer(b) => b,
            Array::Local(v) => return Err(self.passes_array(v, d, "atomicAdd", xs.span)),
            Array::Const(_) => return Err(self.refuse("adds to a constant", xs.span)),
        };
        let [index, by]: [Val; 2] =
            (self.values(rest.iter())?.try_into()).or(Err(super::Reported))?;
        let one = by.known == Some(Lit::U32(1));
        self.f.writes = true;
        self.takes = self.takes.or(Some(span));
        self.touch(Array::Buffer(buffer), &index.e, Does::Take { one }, span);
        let elem = self.whole_const(&index.e);
        let t = self.var("", Ty::U32, false, None);
        self.f.touched.takes.insert(t, Take { buffer, elem, one });
        let e = Expr::AtomicAdd(buffer, Box::new([index.e, by.e]));
        self.emit(StmtKind::Let(t, Some(e)));
        Ok(Val {
            e: Expr::Var(t),
            ty: Ty::U32,
            known: None,
        })
    }

    /// All that `func` and those it calls do with the arrays that places are taken from.
    pub(super) fn changes(&self, func: FuncId) -> Vec<Change> {
        let (mut todo, mut seen, mut out) = (vec![func], vec![], vec![]);
        while let Some(f) = todo.pop() {
            if seen.contains(&f) {
                continue;
            }
            seen.push(f);
            let touched = &self.touched[f.0];
            out.extend(touched.accesses.iter().map(|a| Change {
                param: a.buffer.param,
                elem: a.elem,
                does: a.does,
                span: a.span,
            }));
            todo.extend(touched.calls.iter().map(|c| c.0));
        }
        let taken = |c: &Change| matches!(c.does, Does::Take { .. });
        let from: Vec<u32> = out.iter().filter(|c| taken(c)).map(|c| c.param).collect();
        out.retain(|c| from.contains(&c.param));
        out
    }

    /// An error for each array that places are taken from and that something else is done with; was
    /// there one?
    pub(super) fn takes_beside(&mut self, root: DefId, uses: &AllUses, shared: &[u32]) -> bool {
        let mut bad: Vec<(u32, Span, Span)> = (uses.iter())
            .filter(|(param, _)| !shared.contains(param))
            .filter_map(|(param, u)| Some((*param, u.takes?, u.beside(Group::Add)?.1)))
            .collect();
        bad.sort_by_key(|b| b.0);
        for (param, take, other) in &bad {
            let array = self.param_name(root, *param);
            let msg = format!("this uses `{array}`, from which `atomicAdd` takes numbers: this can't run on the graphics card");
            let d = Diagnostic::error(msg, *other)
                .with_label(*take, "taken here")
                .with_note(format!("the runs add to `{array}` at once, so it can only be added to, with `atomicAdd`, `+=`, `-=`, `++` and `--`: what is in it shows which run came first"));
            self.tell_access(d);
        }
        !bad.is_empty()
    }

    fn param_name(&self, root: DefId, param: u32) -> String {
        let param = self.cx.fn_info(root).params.get(param as usize);
        param.map_or(String::new(), |p| p.name.clone())
    }

    /// `d`, an error for a use of another array at a number that `take` gave, with what is missing.
    pub(super) fn why_not_taken(&self, d: Diagnostic, take: &Take, all: &[Change]) -> Diagnostic {
        let from = self.param_name(take.buffer.root, take.buffer.param);
        let only = format!("`atomicAdd({from}, …)` gives a number that no other turn has only");
        if !take.one {
            return d.with_note(format!("{only} where it adds 1, written out: take the places one by one, `atomicAdd({from}, 0, 1)`"));
        }
        if take.elem.is_none() {
            return d.with_note(format!("{only} where all turns take it from the same element: write its place out, `atomicAdd({from}, 0, 1)`"));
        }
        match take.changed(all) {
            Some(c) => d.with_label(c.span, "changed here").with_note(format!(
                "{only} while nothing but such an `atomicAdd` changes that element of `{from}`"
            )),
            None => d.with_note("the place taken is the turn's own, and none beside it: write to that itself, and give the array elements that hold all that belongs together"),
        }
    }

    /// What the note about a read of `b`, which the runs add to, says of `atomicAdd`.
    pub(super) fn or_take(&self, b: Buffer) -> String {
        match self.program.buffers.get(&b) {
            Some(Ty::U32) => format!(
                "; a number that no other turn gets is `atomicAdd({}, k, 1)`",
                self.param_name(b.root, b.param)
            ),
            _ => String::new(),
        }
    }

    /// `atomicAdd` in the marked function `root`, which has no runs of its own.
    pub(super) fn takes_without_runs(&mut self, root: Frame) {
        let Some(at) = self.takes else { return };
        let msg = format!("`{}` takes a number with `atomicAdd`, and has no runs to take one each: this can't run on the graphics card", root.name);
        self.frames.push(root);
        self.tell(Diagnostic::error(msg, at).with_note("a function for pixels may run twice for one, or for a pixel beside it that is never seen: take the numbers in a function with a loop over an array, or with an `@index`"));
        self.frames.pop();
    }
}
