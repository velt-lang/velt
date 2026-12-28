//! Is a program that was built again the one that runs? A process of `velt dev` may run a program another
//! process built (veltc `dev/handed.rs`), and builds it itself once it runs: then the two are compared,
//! before anything of the running one is touched.
//!
//! Compared by content, as numbers of functions, statics and layouts depend on the way a program was
//! built: the code of each function that something reaches (with what it uses: `Facts`), the texts of the
//! places it names and its lines, `main`'s code and the module state.

use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};
use velt_vir::vir::{Const, Function, Program};

use super::facts::{Facts, FunctionFacts};
use super::{positions, DevSession};

/// Where the code of a program's functions is, which their fingerprints leave out: per function a hash of
/// the texts of the places it names (`StaticData::position`) and of its lines.
pub struct Places(FxHashMap<String, u64>);

impl Places {
    pub fn of(program: &Program) -> Places {
        let of = |f: &Function| (f.symbol.clone(), places(program, f));
        Places(program.funcs.iter().map(of).collect())
    }
}

fn places(program: &Program, func: &Function) -> u64 {
    let mut h = FxHasher::default();
    for i in positions::named(program, func) {
        let text = (program.statics.get(i)).and_then(|s| match s.relocs.first() {
            Some((_, Const::Static(t))) => program.statics.get(t.0 as usize),
            _ => None,
        });
        text.map(|t| &t.bytes).hash(&mut h);
    }
    for at in func.locs.iter().flatten() {
        let file = |f: u32| program.files.get(f as usize);
        at.map(|at| (file(at.file), at.line, at.col)).hash(&mut h);
    }
    h.finish()
}

impl Facts {
    /// The functions, by symbol, in which `other` isn't this version, and what else differs.
    fn unlike(&self, other: &Facts) -> Vec<String> {
        let code = |f: &FunctionFacts| FunctionFacts {
            index: 0,
            ..f.clone()
        };
        let used = |facts: &Facts, key: &String| !facts.unused.contains(key);
        let mut unlike: Vec<String> = (self.funcs.iter())
            .filter(|(key, _)| used(self, key))
            .filter(|(key, f)| {
                let same = |o: &FunctionFacts| used(other, key) && code(o) == code(f);
                !other.funcs.get(*key).is_some_and(same)
            })
            .map(|(key, _)| key.clone())
            .collect();
        let new = (other.funcs.keys()).filter(|k| used(other, k) && !self.funcs.contains_key(*k));
        unlike.extend(new.cloned());
        if self.main != other.main || self.main_code != other.main_code {
            unlike.push("what `main` did".into());
        }
        let state = |f: &Facts| {
            let m = f.module_state.as_ref()?;
            Some((m.key.clone(), m.layout.clone()))
        };
        if state(self) != state(other) {
            unlike.push("the module state".into());
        }
        unlike
    }
}

impl DevSession {
    /// Is `program`, built from the sources of the running version, that version, whose functions are at
    /// `was`? Else the symbols of the functions in which it isn't, in order; nothing is changed then. One
    /// that is becomes what the next version is compared with.
    pub fn is_running(&mut self, program: &Program, was: &Places) -> Result<(), Vec<String>> {
        let Some(running) = &self.running else {
            return Err(vec!["no version runs".into()]);
        };
        let facts = Facts::of(program);
        let mut unlike = running.unlike(&facts);
        let now = Places::of(program);
        let moved = (facts.funcs.keys())
            .filter(|k| !facts.unused.contains(*k) && was.0.get(*k) != now.0.get(*k));
        unlike.extend(moved.cloned());
        if unlike.is_empty() {
            (self.running, self.kept) = (Some(facts), None);
            return Ok(());
        }
        unlike.sort();
        unlike.dedup();
        Err(unlike)
    }
}
