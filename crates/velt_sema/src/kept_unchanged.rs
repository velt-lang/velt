//! A reload of a kept check (`crate::kept`) without an edit: what one would be, before there is any.

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::kept::{finish, KeptCheck};
use crate::kept_again::{check_again, reaches_more};
use crate::kept_literals::{self, GpuCode};
use crate::kept_reload::find_fn;
use crate::kept_versions::{Version, Versions};

impl KeptCheck {
    /// The program again, with the bodies of the functions named `names` checked again (as
    /// they were: the fast path's reload of an edit, before it has edits), from the context kept
    /// after the bodies' check: those bodies' first checks undone (`recheck::forget`), checked
    /// again, and the passes after the bodies' check run (`crate::reanalyze`). `Err` says why a
    /// reload would take the cold check instead. With the program: what is another in the bodies than in the kept
    /// check, if anything is, for which no first edit of theirs would be one of literals alone ([`Versions::edit`]).
    pub fn reload_unchanged(
        &self,
        names: &[String],
        opts: crate::CheckOptions,
    ) -> Result<(Box<crate::hir::Program>, Option<String>), String> {
        struct Shared<'a>(&'a Ctx<'static>, &'a Assumed);
        // SAFETY: the clone is made, used and dropped on sema's thread while this thread waits
        // for it; nothing else uses the kept context meanwhile (`&self`), so the `Rc`s it
        // shares with the clone are never touched from two threads at once.
        unsafe impl Sync for Shared<'_> {}
        impl Shared<'_> {
            // A method, so that the closure captures the wrapper, not the field.
            fn get(&self) -> (&Ctx<'static>, &Assumed) {
                (self.0, self.1)
            }
        }
        let Some(before) = self.owned.before() else {
            return Err("no context kept from before the passes".into());
        };
        let shared = Shared(before, &self.owned.assumed);
        crate::generating::on_sema_thread(|_| {
            let (kept, assumed) = shared.get();
            let mut cx: Ctx<'static> = kept.clone();
            let defs = (names.iter())
                .map(|name| find_fn(&cx, name))
                .collect::<Result<Vec<_>, String>>()?;
            crate::timings::start();
            let from = check_again(&mut cx, &defs, (&[], &[]), |_, _| Ok(()))?;
            let other = kept_literals::bodies(&cx, defs.iter().copied()).and_then(|again| {
                let (was, gpu) = (Version::default(), GpuCode::of(kept));
                Versions::edit(kept, &cx, &was, &again, &gpu).err()
            });
            reaches_more(&mut cx, &defs)?;
            finish(cx, opts, from, assumed.clone()).map(|(p, _)| (p, other))
        })
    }
}
