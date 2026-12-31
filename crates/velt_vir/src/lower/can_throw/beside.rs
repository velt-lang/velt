//! Other answers that take a walk over every body of the program and only read it: which parameters reach a
//! function value (callee_stores.rs), what each function stores (write_effects.rs) and which fields are
//! assigned (index_order.rs). Each is found when the first function asks, and a large program's functions
//! ask for all three. There they are found beside what throws, which takes longer and has cores to spare.

use std::rc::Rc;

use velt_sema::value_params::{self, ValueParams};

use crate::lower::index_order::AssignedFields;
use crate::lower::record::Overview;
use crate::lower::write_effects::{fn_writes, FnWrites};
use crate::lower::Cx;

/// How many definitions a program has for which that is worth the threads: a smaller one may not ask.
const MANY: usize = if cfg!(test) { 1 } else { 4_096 };

#[cfg(test)]
thread_local! {
    /// How many bodies were read on four threads too, and compared (read.rs), and how many of these answers
    /// were found here.
    pub(crate) static BESIDE: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// Those that were found.
#[derive(Default)]
struct Found {
    params: Option<ValueParams>,
    writes: Option<FnWrites>,
    fields: Option<AssignedFields>,
}

impl Cx<'_> {
    /// `work`, with the answers of these that aren't there yet found beside it.
    pub(super) fn with_others_beside<T>(
        &mut self,
        o: Overview<'_>,
        work: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let hir = self.hir;
        let p = hir.program(o);
        // On one core each waits until it is asked for.
        let alone = crate::parallel::jobs() < 2 && !cfg!(test);
        if alone || p.defs.len() < MANY {
            return work(self);
        }
        let keep = self.glue_slots.keep_all;
        let wanted = (
            self.value_params.is_none(),
            self.fn_writes.is_none(),
            self.assigned_fields.is_none(),
        );
        let (out, found) = std::thread::scope(|s| {
            let params = beside(s, wanted.0, || value_params::of_program(p));
            let writes = beside(s, wanted.1, || fn_writes(hir, o, keep));
            let fields = beside(s, wanted.2, || AssignedFields::of(hir, o));
            let out = work(self);
            let found = Found {
                params: params.and_then(done),
                writes: writes.and_then(done),
                fields: fields.and_then(done),
            };
            (out, found)
        });
        #[cfg(test)]
        BESIDE.with(|n| {
            let found = [
                found.params.is_some(),
                found.writes.is_some(),
                found.fields.is_some(),
            ];
            let (read, before) = n.get();
            n.set((read, before + found.iter().filter(|f| **f).count()));
        });
        // (`work` may have asked for one itself.)
        self.value_params = self.value_params.take().or(found.params.map(Rc::new));
        self.fn_writes = self.fn_writes.take().or(found.writes);
        self.assigned_fields = self.assigned_fields.take().or(found.fields);
        out
    }
}

type Handle<'s, T> = std::thread::ScopedJoinHandle<'s, T>;

/// `find` on a thread with the checker's stack, as it goes down the checked bodies; `None` where it isn't
/// wanted or no thread starts: then it is found when it is asked for.
fn beside<'s, 'e, T: Send + 's>(
    s: &'s std::thread::Scope<'s, 'e>,
    wanted: bool,
    find: impl FnOnce() -> T + Send + 's,
) -> Option<Handle<'s, T>> {
    let thread = std::thread::Builder::new()
        .name("velt-worker".into())
        .stack_size(velt_sema::SEMA_STACK_BYTES);
    wanted.then(|| thread.spawn_scoped(s, find).ok()).flatten()
}

/// What it found; its panic is raised here.
fn done<T>(h: Handle<'_, T>) -> Option<T> {
    match h.join() {
        Ok(t) => Some(t),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}
