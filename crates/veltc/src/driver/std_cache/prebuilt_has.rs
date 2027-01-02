//! The library a process of `velt dev` has stays its library ([`super`]), whatever objects the build cache has
//! by the next check: others fill it meanwhile.

use std::collections::HashSet;

use super::*;

impl HookLibrary {
    /// Its modules, of those `found`; `None` where one of them isn't there as the library was linked from it. That a
    /// module is found which it lacks says nothing of it: its object came into the cache since.
    pub(in super::super) fn still_has(&self, found: &Modules) -> Option<Modules> {
        let entries: HashSet<_> = self.entries.iter().filter_map(|e| contents(e)).collect();
        let symbols: HashSet<&str> = self.symbols.iter().map(|s| &**s).collect();
        let mut modules: Vec<&'static str> = (HOOKS.iter().filter(|h| h.prebuilt))
            .filter(|h| symbols.contains(&*prebuilt::symbol(h)))
            // (One object may serve the hooks of several modules, as the executor's does.)
            .map(|h| prebuilt::object_of(h.module_entry, false))
            .collect();
        modules.sort_unstable();
        modules.dedup();
        let as_linked = |module: &str| {
            let (module, f) = found.iter().find(|(m, _)| *m == module)?;
            let same = (f.files.iter()).all(|e| contents(e).is_some_and(|c| entries.contains(&c)));
            same.then(|| (*module, f.clone()))
        };
        modules.into_iter().map(as_linked).collect()
    }

    /// Are `found` its modules, all of them and no other?
    pub(super) fn has_all(&self, found: &Modules) -> bool {
        (self.still_has(found)).is_some_and(|has| has.len() == found.len())
    }
}

/// What the build-stamp entry of a file says it holds, and its path.
fn contents(entry: &str) -> Option<(&str, &str)> {
    let (head, path) = entry.split_once('\t')?;
    Some((head.split(' ').nth(1)?, path))
}

/// The library the running version has std's modules in, if it has.
pub(super) fn running() -> Option<HookLibrary> {
    if !taken().running {
        return None;
    }
    let found = locked(&FOUND).clone();
    found.or_else(|| locked(&PINNED).clone())
}

impl Finder {
    /// The modules for the two libraries, those found for the first and the lasting ones, as this process has them: a
    /// library it has keeps its modules while they are what it was linked from. What is found besides is for the next
    /// start: with the lasting modules the program would restart for it, and the other library, which has yet to be
    /// linked, would have all its modules compiled in meanwhile, for which it may restart too. One that is there
    /// already is taken, but by a process that was handed its version.
    pub(super) fn as_it_runs(
        &self,
        (mut found, mut lasting): (Modules, Modules),
    ) -> (Modules, Modules) {
        let mut all: Modules = found.iter().chain(&lasting).cloned().collect();
        all.sort_by_key(|(m, _)| *m);
        if let Some(has) = lasting::process_has().and_then(|l| l.still_has(&all)) {
            let others = |of: &mut Modules| of.retain(|(m, _)| !has.iter().any(|(h, _)| h == m));
            others(&mut all);
            others(&mut found);
            lasting = has;
        }
        // A process that runs another one's version keeps to that version's library ([`pin`]), also where one of more
        // modules is there: the check behind its program is of that version.
        if let Some(has) = locked(&PINNED).clone().and_then(|l| l.still_has(&all)) {
            return (has, lasting);
        }
        let there = || {
            let key = self.key_of(LIB_HEADER, &found).ok()?;
            self.cache?.path_of(LIB_KIND, &key)
        };
        if there().is_none() {
            if let Some(has) = running().and_then(|l| l.still_has(&all)) {
                found = has;
            }
        }
        (found, lasting)
    }
}
