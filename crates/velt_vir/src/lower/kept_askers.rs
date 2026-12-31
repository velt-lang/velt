//! Who asked about the types that an edit has values of borrowed inside a counted object, and is lowered again for
//! that (kept.rs).

use super::super::boxing::told::News;
use super::super::boxing::Boxing;
use super::super::Cx;
use super::About;

impl Cx<'_> {
    /// More types have values borrowed inside a counted object in `next`, which is as the counted types are but
    /// for that. The set answers one question only (`Cx::unique_refs`): who was told that no other reference to a
    /// value of such a type may be is lowered again. Nobody was of a type that is new in the program.
    pub(super) fn build_askers_again(&mut self, next: &Boxing) -> Result<(), String> {
        let mut askers = vec![];
        for t in self.boxing.new_interior(next) {
            for asker in self.readers.remove(&About::Unique(t)).into_iter().flatten() {
                let Some(asker) = asker else {
                    return Err("the edit changes whether references to a value are unique".into());
                };
                askers.push(asker);
            }
        }
        self.boxing.add_interior(next);
        if askers.is_empty() {
            return Ok(());
        }
        // They are other code now, which may tell something new as an edited function may.
        let once = |cx: &mut Self| (cx.reaches_tasks(), cx.module_sched(), cx.statics_used());
        let was = once(self);
        let sites = self.facts.take_sites();
        let told = self.told(Default::default());
        self.build_readers_again(askers)?;
        self.build_fn_tables();
        if once(self) != was {
            return Err("other code for a value's references needs the whole program".into());
        }
        let new_sites = self.facts.take_sites();
        if let News::ForOthers(what) = self.told_since(told) {
            return Err(format!(
                "other code for a value's references tells lowering something new of the program ({what})"
            ));
        }
        self.facts.keep_sites(&sites, &[]);
        self.facts.keep_sites(&new_sites, &[]);
        Ok(())
    }
}
