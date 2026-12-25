//! What a body's check adds to the context's lists, by their lengths before and after: the parts
//! of them that stay when the check around it is undone (`recheck`).

use crate::ctx::Ctx;

/// Lengths of the lists that checking a body appends to.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Lens {
    pub(super) diags: usize,
    pub(super) throw_checks: usize,
    pub(super) value_stores: usize,
    pub(super) thread_local_uses: usize,
    pub(super) fresh_checks: usize,
    pub(super) fn_hiding: usize,
    pub(super) whole_into: usize,
    pub(super) object_copies: [usize; 10],
    pub(super) fn_values: usize,
    pub(super) part_sites: usize,
    pub(super) write_sites: usize,
    pub(super) setterless: usize,
    pub(super) fn_defs: usize,
    pub(super) closures: usize,
    pub(super) reported: usize,
    pub(super) completed: usize,
    pub(super) globals_done: usize,
    pub(super) once_done: usize,
    pub(super) kept: usize,
    pub(super) class_values: usize,
    /// All definitions (never dropped: a function from before the mark has a smaller id).
    pub(super) defs: usize,
    pub(super) ide: Option<[usize; 4]>,
}

impl Lens {
    pub(crate) fn now(cx: &Ctx) -> Self {
        Lens {
            diags: cx.diags.len(),
            throw_checks: cx.throw_checks.len(),
            value_stores: cx.fn_sites.value_stores.len(),
            thread_local_uses: cx.thread_local_uses.len(),
            fresh_checks: cx.fresh_checks.len(),
            fn_hiding: cx.fn_hiding.len(),
            whole_into: cx.whole.into.len(),
            object_copies: cx.object_copies.mark(),
            fn_values: cx.fn_values.len(),
            part_sites: cx.iface_writes.part_sites.len(),
            write_sites: cx.iface_writes.write_sites.len(),
            setterless: cx.iface_writes.setterless.len(),
            fn_defs: cx.fn_defs.len(),
            closures: cx.closure_defs.len(),
            reported: cx.rec.reported.len(),
            completed: cx.rec.completed.len(),
            globals_done: cx.rec.globals_done.len(),
            once_done: cx.rec.once_done.len(),
            kept: cx.kept_consts.len(),
            class_values: cx.objects.class_values.len(),
            defs: cx.info.len(),
            ide: cx
                .ide
                .as_ref()
                .map(|r| [r.refs.len(), r.types.len(), r.scopes.len(), r.params.len()]),
        }
    }

    /// These lengths, read in a body that one of the parts `keep` holds, once
    /// [`drop_since`]`(m, keep)` has dropped what lay before it. (The constants stay where they
    /// are.)
    pub(super) fn moved(&self, m: &Lens, keep: &[(Lens, Lens)]) -> Lens {
        let kept = |at: usize, s: usize, e: usize| at.min(e).saturating_sub(s);
        let to = |f: &dyn Fn(&Lens) -> usize| {
            let before = keep.iter().map(|(s, e)| kept(f(self), f(s), f(e)));
            f(m) + before.sum::<usize>()
        };
        Lens {
            diags: to(&|l| l.diags),
            throw_checks: to(&|l| l.throw_checks),
            value_stores: to(&|l| l.value_stores),
            thread_local_uses: to(&|l| l.thread_local_uses),
            fresh_checks: to(&|l| l.fresh_checks),
            fn_hiding: to(&|l| l.fn_hiding),
            whole_into: to(&|l| l.whole_into),
            object_copies: std::array::from_fn(|i| to(&|l| l.object_copies[i])),
            fn_values: to(&|l| l.fn_values),
            part_sites: to(&|l| l.part_sites),
            write_sites: to(&|l| l.write_sites),
            setterless: to(&|l| l.setterless),
            fn_defs: to(&|l| l.fn_defs),
            closures: to(&|l| l.closures),
            reported: to(&|l| l.reported),
            completed: to(&|l| l.completed),
            globals_done: to(&|l| l.globals_done),
            once_done: to(&|l| l.once_done),
            kept: self.kept,
            class_values: to(&|l| l.class_values),
            defs: self.defs,
            ide: (self.ide).map(|_| std::array::from_fn(|i| to(&|l| l.ide.map_or(0, |n| n[i])))),
        }
    }

    /// The diagnostics' length.
    pub(crate) fn diags(&self) -> usize {
        self.diags
    }
}

/// What was added from one moment to another while a body was checked.
#[derive(Clone, Copy)]
pub(super) struct Part {
    pub(super) start: Lens,
    pub(super) end: Lens,
    pub(super) of: PartOf,
    /// It read something whose type was not known yet (`recheck::read_open`).
    pub(super) open: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum PartOf {
    /// A body checked on demand (recorded as completed right after its end).
    Body,
    /// Something made once per program. The parts since index `.0` are inside it.
    Once(usize),
}

impl Part {
    pub(super) fn new(start: Lens, end: Lens, of: PartOf, open: bool) -> Part {
        Part {
            start,
            end,
            of,
            open,
        }
    }

    /// Where it ends, with a body's own entry in `RecState::completed`.
    pub(super) fn whole_end(&self) -> Lens {
        let completed = self.end.completed + usize::from(self.of == PartOf::Body);
        Lens {
            completed,
            ..self.end
        }
    }
}

impl Part {
    /// This part once [`drop_since`]`(m, keep)` has dropped what lay before it, `base` parts
    /// before the first one kept.
    pub(super) fn moved(&self, m: &Lens, keep: &[(Lens, Lens)], base: usize) -> Part {
        Part {
            start: self.start.moved(m, keep),
            end: self.end.moved(m, keep),
            of: match self.of {
                PartOf::Body => PartOf::Body,
                PartOf::Once(from) => PartOf::Once(from + base),
            },
            open: self.open,
        }
    }
}

/// The (start, end) of the parts `parts` that are inside no other one.
pub(super) fn outermost(parts: &[Part]) -> Vec<(Lens, Lens)> {
    let mut out = vec![];
    let mut i = parts.len();
    while let Some(p) = i.checked_sub(1).map(|k| parts[k]) {
        out.push((p.start, p.whole_end()));
        i = match p.of {
            PartOf::Body => i - 1,
            PartOf::Once(from) => from.min(i - 1),
        };
    }
    out.reverse();
    out
}

/// Keep, of `v`'s elements from `from` on, those inside `keep` (index ranges), in order; returns
/// the others.
pub(super) fn keep_ranges<T>(v: &mut Vec<T>, from: usize, keep: &[(usize, usize)]) -> Vec<T> {
    let tail = v.split_off(from.min(v.len()));
    let mut dropped = vec![];
    for (i, x) in tail.into_iter().enumerate() {
        if keep.iter().any(|&(s, e)| (s..e).contains(&(from + i))) {
            v.push(x);
        } else {
            dropped.push(x);
        }
    }
    dropped
}
