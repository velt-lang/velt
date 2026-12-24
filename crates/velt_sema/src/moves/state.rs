//! Per-program-point ownership state: for every local, whether it is (maybe) wholly moved,
//! which sub-paths (fields / option payload) are moved, and whether it is (maybe)
//! uninitialized. `None` flow = unreachable.

use std::collections::{BTreeMap, BTreeSet};

use velt_common::Span;

/// Sub-path of a local: field indices; `UNWRAP` is the payload of a `T | null`, `VARIANT` the
/// member of a union.
pub(crate) type Path = Vec<u32>;
pub(crate) const UNWRAP: u32 = u32::MAX;
pub(crate) const VARIANT: u32 = u32::MAX - 1;

/// Only the locals something is known about are stored (a local absent from a set or map is
/// not moved, not uninitialized, not captured): a loop clones, joins and compares the state a
/// few times per pass, and a state holding every local of the function made a function of
/// many loops (and so many locals) quadratic.
#[derive(Clone, Default)]
pub(crate) struct State {
    /// The locals (maybe) wholly moved.
    moved: BTreeSet<usize>,
    /// Per local: its moved sub-paths, sorted; never an empty list.
    partial: BTreeMap<usize, Vec<Path>>,
    /// The locals (maybe) uninitialized.
    uninit: BTreeSet<usize>,
    /// Every move that may have left each local moved here, and how (one per path that
    /// reaches this point: a soft move in a loop body and one before the loop, or one per
    /// branch). A use blames all of them, so each soft move used again becomes a share. Never
    /// an empty list.
    moved_at: BTreeMap<usize, Vec<MoveSite>>,
    /// The escaping closures that (maybe) captured each local by value: assigning the local
    /// afterwards, or reading it after a closure assigned it, needs a shared cell
    /// (`LocalDef::boxed`), unless every one of them is gone (its holder's block ended).
    captured: BTreeMap<usize, Captured>,
}

/// How a place was moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MoveKind {
    Plain,
    /// Captured by value by an escaping closure.
    Closure,
    /// An argument of an async call that becomes a clone if the place is used again
    /// (`FnInfo::soft_moves`).
    Soft,
}

/// A move of a local: where, and how.
pub(crate) type MoveSite = (Span, MoveKind);

impl PartialEq for State {
    /// Move sites compare as sets (a loop's fixpoint must also have collected every site).
    fn eq(&self, o: &Self) -> bool {
        let same_sites = |a: &Vec<MoveSite>, b: &Vec<MoveSite>| {
            a.len() == b.len() && a.iter().all(|x| b.contains(x))
        };
        self.moved == o.moved
            && self.partial == o.partial
            && self.uninit == o.uninit
            && self.captured == o.captured
            && self.moved_at.len() == o.moved_at.len()
            && self
                .moved_at
                .iter()
                .zip(&o.moved_at)
                .all(|((i, a), (j, b))| i == j && same_sites(a, b))
    }
}

pub(crate) type Flow = Option<State>;

/// The by-value captures of a local by the escaping closures there may be.
#[derive(Clone, PartialEq)]
pub(crate) struct Captured {
    /// Where the last of them was made.
    pub at: Span,
    /// What holds each of them: a local, while it is known, or anything (`None`).
    pub holders: BTreeSet<Option<usize>>,
    /// Whether one of them assigns the variable.
    pub writes: bool,
}

impl State {
    /// The state at a function's entry: nothing moved, uninitialized or captured. (`_locals`,
    /// the function's number of locals, is not needed by the sparse sets.)
    pub fn new(_locals: usize) -> Self {
        State::default()
    }

    /// How many facts the state holds (`crate::check_work`).
    pub fn entries(&self) -> usize {
        self.moved.len()
            + self.partial.len()
            + self.uninit.len()
            + self.moved_at.len()
            + self.captured.len()
    }

    /// Is any part of any local moved?
    pub fn any_moved(&self) -> bool {
        !self.moved.is_empty() || !self.partial.is_empty()
    }

    /// Is local `i` moved as a whole?
    pub fn is_moved(&self, i: usize) -> bool {
        self.moved.contains(&i)
    }

    /// Is any part of `path` of local `i` moved?
    pub fn overlaps(&self, i: usize, path: &[u32]) -> bool {
        self.moved.contains(&i)
            || self.partial.get(&i).is_some_and(|ps| {
                ps.iter()
                    .any(|p| p.starts_with(path) || path.starts_with(p))
            })
    }

    /// The moves that may have left local `i` moved here.
    pub fn moved_at(&self, i: usize) -> &[MoveSite] {
        self.moved_at.get(&i).map_or(&[], Vec::as_slice)
    }

    pub fn is_uninit(&self, i: usize) -> bool {
        self.uninit.contains(&i)
    }

    pub fn set_uninit(&mut self, i: usize, uninit: bool) {
        if uninit {
            self.uninit.insert(i);
        } else {
            self.uninit.remove(&i);
        }
    }

    /// The by-value captures of local `i` by escaping closures, if any.
    pub fn captured(&self, i: usize) -> Option<&Captured> {
        self.captured.get(&i)
    }

    /// Does an escaping closure that assigns local `i` hold it?
    pub fn closure_writes(&self, i: usize) -> bool {
        self.captured(i).is_some_and(|c| c.writes)
    }

    /// An escaping closure made at `at`, which `holder` holds, captures local `i` by value, as the
    /// ones before it do; `writes`: it assigns the variable.
    pub fn capture(&mut self, i: usize, at: Span, holder: Option<usize>, writes: bool) {
        let c = self.captured.entry(i).or_insert_with(|| Captured {
            at,
            holders: BTreeSet::new(),
            writes,
        });
        c.at = at;
        c.holders.insert(holder);
        c.writes |= writes;
    }

    /// Local `i` is given a value its closures don't share with it: it is another variable now.
    pub fn forget_captured(&mut self, i: usize) -> Option<Captured> {
        self.captured.remove(&i)
    }

    pub fn clear(&mut self, i: usize) {
        self.moved.remove(&i);
        self.partial.remove(&i);
        // Else a later join could blame (and soften) this stale move for a new one.
        self.moved_at.remove(&i);
    }

    pub fn reinit(&mut self, i: usize, path: &[u32]) {
        if path.is_empty() {
            self.clear(i);
            self.uninit.remove(&i);
        } else if let Some(ps) = self.partial.get_mut(&i) {
            ps.retain(|p| !p.starts_with(path));
            if ps.is_empty() {
                self.partial.remove(&i);
            }
        }
    }

    /// Local `i` left its scope: nothing reads it again (its `let` sets it anew), so what is
    /// known of it isn't carried through every branch after the scope (`super::scopes`).
    pub fn forget(&mut self, i: usize) {
        self.clear(i);
        self.uninit.remove(&i);
        self.captured.remove(&i);
    }

    /// Local `holder` left its block: captures by the closure it held no longer count.
    pub fn drop_holder(&mut self, holder: usize) {
        self.captured.retain(|_, c| {
            c.holders.remove(&Some(holder));
            !c.holders.is_empty()
        });
    }

    /// Local `holder` was moved: the closure it held lives on somewhere unknown.
    pub fn escape_holder(&mut self, holder: usize) {
        for c in self.captured.values_mut() {
            if c.holders.remove(&Some(holder)) {
                c.holders.insert(None);
            }
        }
    }

    pub fn mark_moved(&mut self, i: usize, path: &[u32], at: Span, kind: MoveKind) {
        if path.is_empty() {
            self.moved.insert(i);
        } else {
            let ps = self.partial.entry(i).or_default();
            if !ps.iter().any(|p| path.starts_with(p)) {
                ps.push(path.to_vec());
                ps.sort();
            }
        }
        let sites = self.moved_at.entry(i).or_default();
        if !sites.contains(&(at, kind)) {
            sites.push((at, kind));
        }
    }
}

pub(crate) fn join(a: Flow, b: Flow) -> Flow {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(mut a), Some(b)) => {
            // Only the locals `b` knows something about can change `a`.
            a.moved.extend(b.moved);
            a.uninit.extend(b.uninit);
            for (i, ps) in b.partial {
                let mine = a.partial.entry(i).or_default();
                for p in ps {
                    if !mine.contains(&p) {
                        mine.push(p);
                    }
                }
                mine.sort();
            }
            for (i, sites) in b.moved_at {
                let mine = a.moved_at.entry(i).or_default();
                for site in sites {
                    if !mine.contains(&site) {
                        mine.push(site);
                    }
                }
            }
            for (i, y) in b.captured {
                match a.captured.get_mut(&i) {
                    Some(x) => {
                        x.holders.extend(y.holders);
                        x.writes |= y.writes;
                    }
                    None => {
                        a.captured.insert(i, y);
                    }
                }
            }
            Some(a)
        }
    }
}
