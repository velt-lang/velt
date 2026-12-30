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

/// A program by content: its functions that something reaches.
#[derive(Debug, PartialEq, Eq)]
pub struct Whole(FxHashMap<String, One>);

/// A function by content.
#[derive(Debug, PartialEq, Eq)]
struct One {
    /// A hash of its code, of what that uses and of its lines.
    code: u64,
    /// How it is called.
    signature: velt_vir::fingerprint::Fingerprint,
    /// How many statements it has.
    size: usize,
}

impl Whole {
    pub fn of(program: &Program) -> Whole {
        let canon = Canon::new(program, Mode::Link);
        let unused = unused(program);
        let of = crate::bodies::each(&program.funcs, |f| {
            if unused.contains(&f.symbol) {
                return None;
            }
            let f = f.whole();
            let one = One {
                code: whole(program, &canon, &f),
                signature: canon.signature(&f),
                size: f.blocks.iter().map(|b| b.stmts.len() + 1).sum(),
            };
            Some((f.symbol.clone(), one))
        });
        Whole(of.into_iter().flatten().collect())
    }

    /// Has this program, where it isn't `sources`, only more than that one: functions `sources` lacks, and
    /// functions of std's or that the compiler made which are called the same and have more code (one that looks
    /// at each class an `any` may hold has a case for one more class)? Not where a function of the program's
    /// own differs, or one is missing.
    pub fn has_only_more_than(&self, sources: &Whole) -> bool {
        let of_std = |symbol: &str| symbol.starts_with("_V3std") || symbol.starts_with("_G");
        sources
            .0
            .iter()
            .all(|(symbol, one)| match self.0.get(symbol) {
                Some(runs) if runs == one => true,
                Some(runs) => {
                    of_std(symbol) && runs.signature == one.signature && runs.size > one.size
                }
                None => false,
            })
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
