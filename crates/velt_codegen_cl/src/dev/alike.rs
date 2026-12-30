//! Is a program that was built again the one that runs? A process of `velt dev` may run a program another
//! process built (veltc `dev/handed.rs`), and builds it itself once it runs: then the two are compared,
//! before anything of the running one is touched.
//!
//! Compared by content, as numbers of functions, statics and layouts depend on the way a program was
//! built, and with nothing left out: the fingerprints a reload compares versions by don't count what a
//! reload makes good itself (the layouts of async state, tables deep down, the places in texts; `Mode`).
//! Here the code of each function that something reaches counts with all it uses, down to the last
//! table, and its lines.
//!
//! Functions are all there is to compare: a program has no other list of what runs or is asked for. The
//! initializers and the state of its modules are in a table that its entry's code names, what C calls is a
//! function that is exported or that a static names (both count as reached), and a process static is a word
//! that nobody but code reads. What nothing reaches of the rest (a layout, a static, a debugger's type)
//! isn't read by anything.

use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};
use velt_vir::fingerprint::{Canon, Mode};
use velt_vir::vir::{Function, Program};

use super::facts::unused;
use super::running::Running;
use super::DevSession;

/// A program by content: per function that something reaches a hash of its code, of what that uses and
/// of its lines.
#[derive(Debug, PartialEq, Eq)]
pub struct Whole(FxHashMap<String, u64>);

impl Whole {
    pub fn of(program: &Program) -> Whole {
        let canon = Canon::new(program, Mode::Link);
        let unused = unused(program);
        let of = crate::bodies::each(&program.funcs, |f| {
            let used = !unused.contains(&f.symbol);
            used.then(|| (f.symbol.clone(), whole(program, &canon, &f.whole())))
        });
        Whole(of.into_iter().flatten().collect())
    }

    /// The functions, by symbol, that differ in `other` or that only one of the two has; in order.
    fn unlike(&self, other: &Whole) -> Vec<String> {
        let differs = |k: &&String| self.0.get(*k) != other.0.get(*k);
        let mut unlike: Vec<String> = (self.0.keys()).filter(differs).cloned().collect();
        let new = other.0.keys().filter(|k| !self.0.contains_key(*k));
        unlike.extend(new.cloned());
        unlike.sort();
        unlike
    }
}

fn whole(program: &Program, canon: &Canon, func: &Function) -> u64 {
    let mut h = FxHasher::default();
    canon.function(func).hash(&mut h);
    (
        func.linkage as u8,
        func.stops_unwind,
        func.baseline,
        func.is_poll,
    )
        .hash(&mut h);
    func.target.hash(&mut h);
    for at in func.locs.iter().flatten() {
        let file = |f: u32| program.files.get(f as usize);
        at.map(|at| (file(at.file), at.line, at.col)).hash(&mut h);
    }
    h.finish()
}

impl DevSession {
    /// Is `program`, built from the sources of the running version, that version, which is `was` by content?
    /// Else the symbols of the functions in which it isn't, in order; nothing is changed then. One that is
    /// becomes what the next version is compared with.
    pub fn is_running(&mut self, program: &Program, was: &Whole) -> Result<(), Vec<String>> {
        if self.running.is_none() {
            return Err(vec!["no version runs".into()]);
        }
        let unlike = was.unlike(&Whole::of(program));
        if unlike.is_empty() {
            (self.running, self.kept) = (Some(Running::of(program)), None);
            return Ok(());
        }
        Err(unlike)
    }
}
