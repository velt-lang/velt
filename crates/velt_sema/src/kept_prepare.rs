//! What the next reload needs and can be made before it is asked for, while nobody waits
//! ([`KeptCheck::prepare`]).

use super::KeptCheck;
use crate::kept_literals::GpuCode;
use crate::kept_probe::probe;
use crate::SourceModule;

impl KeptCheck {
    /// Makes the copy of the kept context that the next reload checks its edit in, unless there
    /// is one. It takes longer than the check of a small edit, so the dev host makes it once it
    /// has answered a reload, when nobody waits for it. Before the first reload, also what the
    /// source rewrites and scans find in each module. `opts`: what reloads are checked with.
    pub fn prepare(&self, opts: crate::CheckOptions) {
        if let Some(before) = &self.owned.before {
            self.copies.prepare(before);
            self.gpu.get_or_init(|| GpuCode::of(before));
            if let Some((done, program)) = &self.owned.finished {
                let copy = || crate::kept_unit::copy(self.cx(), done, program);
                self.copies.prepare_unit(copy);
            }
            self.scan(opts);
        }
    }

    /// The source rewrites and scans of the modules the check was given, unless a reload has their
    /// answers already.
    fn scan(&self, opts: crate::CheckOptions) {
        let Some(input) = self.owned.input.as_deref() else {
            return;
        };
        let Some(root) = input.iter().position(|m| m.path == "main") else {
            return;
        };
        let asked = self.scans.lock().is_ok_and(|s| !s.is_empty());
        if !asked {
            struct Shared<'a>(
                &'a [SourceModule],
                &'a std::sync::Mutex<crate::kept_scans::Scans>,
            );
            // SAFETY: as in `reload_as`: the modules are only read, on sema's thread, while this
            // one waits for it.
            unsafe impl Sync for Shared<'_> {}
            impl<'a> Shared<'a> {
                // A method, so that the closure captures the wrapper, not its fields.
                fn get(&self) -> &Self {
                    self
                }
            }
            let shared = Shared(input, &self.scans);
            crate::generating::on_sema_thread(|_| {
                let &Shared(modules, scans) = shared.get();
                probe(modules, root, opts, &[], scans);
            });
        }
    }

    /// Has the next reload what [`Self::prepare`] makes?
    pub fn is_prepared(&self) -> bool {
        self.copies.is_ready() && self.scans.lock().is_ok_and(|s| !s.is_empty())
    }
}
