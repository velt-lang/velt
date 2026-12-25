//! E3 (#5224): code that runs on the workers reads a variable of the entry's module that is
//! declared after the install. Each worker copies the program's module state at the install
//! (velt/task `installOnWorkers`), when that variable has no value yet. In Node, with one copy
//! for the process, a request that comes once the declaration ran reads it; a worker's copy never
//! gets it. Where the line to the install is not known, the worker stops at the read
//! (std/lang/hooks/sched_isolate.velt `notCopied`).

use rustc_hash::FxHashSet;

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E};
use crate::ownership::local_closures::walk::{self, Visit};
use crate::WorkerClass;

use super::module_installs::initializer;
use super::worker_late::{in_entry, Before};
use super::worker_writes::{slot_name, Isolate};

/// The reads of variables of the entry's module in `isolate`'s code, the first of each.
pub(super) fn entry_reads(cx: &Ctx, isolate: &Isolate) -> Vec<(DefId, Span)> {
    let mut v = Reads {
        cx,
        seen: FxHashSet::default(),
        out: vec![],
    };
    for &d in &isolate.fns {
        if !cx.try_fn(d).is_some_and(|i| in_entry(cx, i.module)) {
            continue;
        }
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            walk::block(&f.body.block, &mut v);
        }
    }
    v.out
}

/// Report E3 for those of `reads` declared after every install at `spans`: the variables.
pub(super) fn check_unready(
    cx: &mut Ctx,
    reads: Vec<(DefId, Span)>,
    before: &Before,
    spans: &[Span],
) -> FxHashSet<DefId> {
    let mut out = FxHashSet::default();
    if reads.is_empty() {
        return out;
    }
    let Some(cut) = before.last_install(cx, spans) else {
        return out;
    };
    for (d, read) in reads {
        // Its initializer ends after the install starts: it follows it, or holds it.
        let Some(init) = initializer(cx, d).map(|e| e.span) else {
            continue;
        };
        let Some(declared) = cx.global(d).map(|g| g.src.span) else {
            continue;
        };
        if init.hi.max(declared.hi) <= cut {
            continue;
        }
        let holds = spans
            .iter()
            .any(|s| s.file == init.file && init.lo <= s.lo && s.hi <= init.hi);
        let name = slot_name(cx, d);
        let help = match holds {
            true => format!("help: `{name}` is what the install gives `main`; use it there, not in the code the workers run"),
            false => format!("help: declare `{name}` above the install"),
        };
        cx.error(
            Diagnostic::error(
                format!("the handler reads `{name}`, which has no value yet when it is installed on the workers"),
                read,
            )
            .with_label(declared, format!("`{name}` is declared here, after the install"))
            .with_label(spans[0], "the handler is installed on the workers here")
            .with_note("each worker copies the program's module variables at the install, and never sees one declared after it")
            .with_note(help),
        );
        out.insert(d);
    }
    out
}

struct Reads<'a, 'm> {
    cx: &'a Ctx<'m>,
    seen: FxHashSet<DefId>,
    out: Vec<(DefId, Span)>,
}

impl Visit for Reads<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let E::Global(d) = e.kind else { return };
        let copied = self.cx.global(d).is_some_and(|g| {
            let class = self.cx.modules.get(g.module).map(|m| m.worker_class);
            g.stored
                && g.name != velt_syntax::ast::IMPORT_META
                && in_entry(self.cx, g.module)
                && class != Some(WorkerClass::Process)
        });
        // A class's value has its slot before the file's first statement.
        let class = || self.cx.objects.class_values.iter().any(|(_, g)| *g == d);
        if copied && !class() && self.seen.insert(d) {
            self.out.push((d, e.span));
        }
    }
}
