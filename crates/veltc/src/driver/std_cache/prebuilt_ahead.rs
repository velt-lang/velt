//! Looks for the objects of `velt dev`'s libraries ([`super`]) while the program's files are read and parsed: some
//! twenty manifests to read and check, which the first hook the check meets would wait for.

use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;

use super::*;

/// A finder at work beside the load, for the first check that follows.
pub(crate) struct Ahead(Mutex<Option<JoinHandle<Option<Finder>>>>);

impl Ahead {
    pub(crate) fn begin(opts: &BuildOptions, verbose: bool) -> Ahead {
        let opts = opts.clone();
        let look = move || {
            let finder = Finder::looking(&opts, verbose)?;
            if let Some(library) = &finder.jit {
                finder.looked(library);
            }
            Some(finder)
        };
        let named = std::thread::Builder::new().name("velt-hooks".into());
        Ahead(Mutex::new(named.spawn(look).ok()))
    }

    /// `None`: it was taken, or failed. The check looks for itself.
    pub(super) fn take(&self) -> Option<Option<Finder>> {
        let at_work = (self.0.lock().unwrap_or_else(PoisonError::into_inner)).take()?;
        at_work.join().ok()
    }
}

impl Finder {
    /// The finder of a check for `velt dev`'s JIT with `opts` (`verbose`: `-v`), `None` where it
    /// uses no prebuilt objects: it looks up what a debug build would. `ahead`: one is at work already.
    pub(crate) fn for_jit(
        opts: &BuildOptions,
        verbose: bool,
        ahead: Option<&Ahead>,
    ) -> Option<Finder> {
        entries().clear();
        lasting::begins();
        (ahead.and_then(Ahead::take)).unwrap_or_else(|| Finder::looking(opts, verbose))
    }

    fn looking(opts: &BuildOptions, verbose: bool) -> Option<Finder> {
        let mut finder = Finder::new(opts, false)?;
        finder.jit = Some(Library::new(verbose));
        Some(finder)
    }

    /// [`Self::qualifying`], looked for once.
    pub(super) fn looked<'l>(&self, library: &'l Library) -> &'l (Modules, Modules) {
        library.looked.get_or_init(|| self.qualifying())
    }
}
