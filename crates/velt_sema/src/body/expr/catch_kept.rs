//! The narrowing of a variable a `try` body assigns, kept after the body when every value the
//! body assigns it is one the narrowing it had before the `try` allows (#4457):
//!
//! ```ts
//! let s: string | null = "a";
//! try { s = "bb"; f(); } catch (e) { … }
//! s.length;
//! ```
//!
//! The `catch` can be entered at any point of the body, so it starts with the narrowing that
//! holds at all of them: the one before the `try` when no assignment in the body widens it, as
//! TypeScript types it. Each assignment unnarrows its variable and narrows it to what it was
//! assigned; the body's block drops what it narrowed when it ends, which would leave the variable
//! unnarrowed after it. An assignment that leaves the variable narrower than (or as narrow as)
//! it was before keeps it; any other unnarrowing (another union member assigned, a compound
//! assignment of a union, a loop's, a field's) widens it for good.
//!
//! What the body's end leaves is so the join of the narrowings at every point of it (#4474):
//!
//! ```ts
//! let x: string | number = 1;
//! try { x = "s"; f(); x = 2; } catch (e) { typeof x; }   // `string | number` in the `catch`
//! ```
//!
//! The `catch` and the code after the `try` are checked with it, so a `catch` may take a call
//! through `any`'s `TypeError` when the body only loses facts ([`only_lost`]).

use crate::body::cast_narrowed::tested;
use crate::body::locals::NarrowState;
use crate::body::FnCx;
use crate::hir::LocalId;

/// A `try` body with a `catch` being checked (`try_stmt`).
#[derive(Clone)]
pub(crate) struct TryKept {
    /// Its first local: those before it are declared outside it.
    outer: usize,
    /// The narrowing at its start.
    before: NarrowState,
    /// Outer variables an assignment in it left at least as narrow as `before` has them.
    kept: Vec<LocalId>,
    /// Outer variables something in it unnarrowed otherwise.
    widened: Vec<LocalId>,
}

impl FnCx<'_, '_> {
    /// A `try` body with a `catch` starts here, with its first local `outer` and the narrowing
    /// `before`.
    pub(crate) fn open_try_kept(&mut self, outer: usize, before: NarrowState) {
        self.f.try_kept.push(TryKept {
            outer,
            before,
            kept: vec![],
            widened: vec![],
        });
    }

    /// The `try` body ends: the narrowing `before` had of each variable it kept is back.
    pub(crate) fn close_try_kept(&mut self) {
        let t = self.f.try_kept.pop().expect("ICE: try_kept stack");
        let kept = t.kept.iter().filter(|l| !t.widened.contains(l));
        for &l in kept {
            for (s, (n, m, c, x)) in self.f.scopes.iter_mut().zip(&t.before) {
                if n.contains(&l) && !s.narrowed.contains(&l) {
                    s.narrowed.push(l);
                    s.narrowed.extend(n.iter().filter(|x| **x == tested(l)));
                }
                for f in m.iter().filter(|f| f.0 == l) {
                    if !s.members.contains(f) {
                        s.members.push(f.clone());
                    }
                }
                for f in c.iter().filter(|f| f.0 == l) {
                    if !s.classes.contains(f) {
                        s.classes.push(f.clone());
                    }
                }
                for f in x.iter().filter(|f| f.0 == l) {
                    if !s.excluded.contains(f) {
                        s.excluded.push(*f);
                    }
                }
            }
        }
    }

    /// Local `l` is unnarrowed by something other than an assignment of a value
    /// [`assigned_in_try`](Self::assigned_in_try) accepts.
    pub(crate) fn widened_in_try(&mut self, l: LocalId) {
        for t in &mut self.f.try_kept {
            if (l.0 as usize) < t.outer && !t.widened.contains(&l) {
                t.widened.push(l);
            }
        }
    }

    /// Local `l` was assigned and narrowed to its new value: in each `try` body around it that it
    /// is declared outside of, kept when that narrowing implies the one the body started with and
    /// no closure assigns `l`.
    pub(crate) fn assigned_in_try(&mut self, l: LocalId) {
        if self.f.try_kept.is_empty() {
            return;
        }
        let now = self.narrow_state();
        // A closure that assigns `l` may run in the body after this assignment (a call of it):
        // what the body ends with is not this narrowing.
        let by_closure = self.closure_assignment(l).is_some();
        for t in &mut self.f.try_kept {
            if (l.0 as usize) >= t.outer {
                continue;
            }
            let list = match !by_closure && implies(&now, &t.before, l) {
                true => &mut t.kept,
                false => &mut t.widened,
            };
            if !list.contains(&l) {
                list.push(l);
            }
        }
    }
}

/// Is `now`'s narrowing of `l` at least as narrow as `before`'s: each fact `before` has of it
/// holds in `now` (a union's members, a subset)?
pub(crate) fn implies(now: &NarrowState, before: &NarrowState, l: LocalId) -> bool {
    let non_null = |st: &NarrowState| st.iter().any(|s| s.0.contains(&l));
    let members = |st: &NarrowState| {
        let mut sets = st.iter().flat_map(|s| s.1.iter()).filter(|f| f.0 == l);
        sets.next().map(|f| {
            let mut vs = f.1.clone();
            sets.for_each(|g| vs.retain(|v| g.1.contains(v)));
            vs
        })
    };
    let classes = |st: &NarrowState| -> Vec<_> {
        st.iter()
            .flat_map(|s| s.2.iter())
            .filter(|f| f.0 == l)
            .map(|f| f.1.clone())
            .collect()
    };
    let excluded = |st: &NarrowState| -> Vec<_> {
        st.iter()
            .flat_map(|s| s.3.iter())
            .filter(|f| f.0 == l)
            .map(|f| f.1)
            .collect()
    };
    let now_non_null = non_null(now);
    let members_ok = match (members(before), members(now)) {
        (None, _) => true,
        (Some(b), Some(n)) => n.iter().all(|v| b.contains(v)),
        (Some(_), None) => false,
    };
    (!non_null(before) || now_non_null)
        && members_ok
        && classes(before).iter().all(|c| classes(now).contains(c))
        && (excluded(before).iter())
            .all(|x| (now_non_null && x.by_non_null()) || excluded(now).contains(x))
}

/// Does each scope of `now` hold only facts of `before`'s, in whatever order: has a `try` body
/// that started with `before` and ended with `now` only lost facts? One it established would
/// not hold where the `catch` is entered before it.
pub(crate) fn only_lost(before: &NarrowState, now: &NarrowState) -> bool {
    fn within<T: PartialEq>(now: &[T], before: &[T]) -> bool {
        now.iter().all(|v| before.contains(v))
    }
    before.len() == now.len()
        && before
            .iter()
            .zip(now)
            .all(|((n, m, c, x), (n2, m2, c2, x2))| {
                within(n2, n) && within(m2, m) && within(c2, c) && within(x2, x)
            })
}
