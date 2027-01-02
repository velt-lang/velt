//! What a swap leaves with its old code: the function values made before it whose function captures
//! something else now or is gone (velt_sema `ClosureNames::left`). Their environment holds what the
//! old code reads, so they go on with that; the function around them makes new ones when it runs again.
//!
//! The program counts them (velt_vir `lower/closure/living.rs`). When none is left within
//! [`PATIENCE`], everything runs the new code and nothing is said. While some stay, old code would
//! run for good: the supervisor makes the restart ready that the save would have been, beside the
//! running program (`dev/restart_behind.rs`), and gives it up if the last of them ends first. It does the same
//! for a program that stands still, as a module-level value it needs threw when it was made for the first time
//! (velt_codegen_cl `DevSession::stopped`).
//!
//! A function that captures nothing has no environment, so nobody knows how many values of one that is gone there
//! are. Of these it is seen whether one is called once the program had its time (velt_codegen_cl `dev/gone.rs`).

use std::time::{Duration, Instant};

use velt_codegen_cl::DevSession;
use velt_common::SourceMap;
use velt_sema::ClosureNames;

use crate::dev::handover::ReadFile;
use crate::dev::told::Told;

/// How long the function values made before a swap may take to end by themselves: a page drawn again
/// makes its own anew at the next frame.
const PATIENCE: Duration = Duration::from_secs(1);

/// Overrides [`PATIENCE`], in milliseconds: tests that look at what old code does set it longer than they
/// take.
const PATIENCE_ENV: &str = "VELT_DEV_OLD_CODE_MS";

/// `$VELT_DEV_OLD_CODE_MS`.
fn patience() -> Option<Duration> {
    let set = std::env::var(PATIENCE_ENV).ok()?;
    Some(Duration::from_millis(set.trim().parse().ok()?))
}

/// The same for a program that asks to be told of swaps (`velt/dev`'s `onSwap`): it makes them anew itself, all of a
/// large page at once.
const PATIENCE_WITH_ONE_THAT_ASKS: Duration = Duration::from_secs(3);

/// How often their count is looked at: until it is known whether they stay, while a restart is made ready
/// for them, and later, as code that ran at the swap may still make one.
const LOOKS: [Duration; 3] = [
    Duration::from_millis(20),
    Duration::from_millis(50),
    Duration::from_secs(1),
];

/// A closure of a version before the running one that has another in its place now, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Old {
    /// The name it had, by which it is counted.
    name: String,
    /// The closures whose code made its values (`LeftClosure::within`).
    makers: Vec<String>,
    /// What became of it, as people know it.
    shown: String,
    /// Since when values of it live though it is old, at every look: a save begins nothing anew, so that
    /// somebody who saves all the time doesn't put the restart off for good.
    over: Option<Instant>,
}

/// The closures of one swap that others took the place of.
#[derive(Clone, Default)]
pub(super) struct Left(Vec<Old>);

impl Left {
    pub fn of(closures: &ClosureNames, sm: &SourceMap) -> Left {
        let old = closures.left().into_iter().map(|l| {
            let Some(span) = l.span else {
                let around = l.was.split("::{closure#").next().unwrap_or(&l.was);
                let around = around.rsplit("::").next().unwrap_or(around);
                return Old {
                    name: l.was.clone(),
                    makers: l.within.clone(),
                    shown: format!("a function in `{around}` is gone"),
                    over: None,
                };
            };
            let at = velt_common::shown::shown(&sm.get(span.file).path);
            let (line, _) = sm.line_col(span.file, span.lo);
            let what = match &l.declared {
                Some(name) => format!("`{name}` ({at}:{line})"),
                None => format!("the function at {at}:{line}"),
            };
            Old {
                name: l.was.clone(),
                makers: l.within.clone(),
                shown: format!("{what} captures something else now"),
                over: None,
            }
        });
        Left(old.collect())
    }

    /// Those the running program may keep values of: what it made of the others it doesn't count.
    pub fn counted(mut self, session: &DevSession) -> Left {
        self.0
            .retain(|old| session.living(&old.name) < velt_vir::tls::LIVING_UNCOUNTED);
        self
    }

    /// Their names before the save.
    pub fn names(&self) -> Vec<String> {
        self.0.iter().map(|old| old.name.clone()).collect()
    }

    /// Each with the closures whose code made its values.
    pub fn makers(&self) -> Vec<(String, Vec<String>)> {
        let of = self.0.iter();
        of.map(|old| (old.name.clone(), old.makers.clone()))
            .collect()
    }
}

/// The closures of all versions before the running one that others took the place of.
pub(super) struct Stale {
    left: Left,
    /// Instead of the time there is by itself.
    patience: Option<Duration>,
    /// Every source file of the running version.
    pub files: Vec<ReadFile>,
    /// The supervisor makes a restart ready for them.
    told: bool,
    /// The sources don't build: a restart would run no more of them than this program does.
    pub broken: bool,
    /// Since when the program may come to module-level values it never made before.
    first: Option<Instant>,
    /// Since when functions are gone that a value may call; and what became of their calls.
    gone: Option<(Instant, Calls)>,
    /// The program's root file, as people know it.
    pub root: String,
}

/// What is known of the calls of functions that are gone.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Calls {
    /// The program has its time still.
    NotAsked,
    Noted,
    /// There was one: the supervisor was told.
    Seen,
}

impl Default for Stale {
    fn default() -> Stale {
        Stale {
            left: Left::default(),
            patience: patience(),
            files: vec![],
            told: false,
            broken: false,
            first: None,
            gone: None,
            root: String::new(),
        }
    }
}

impl Stale {
    /// A version is swapped in, built from `files`, that leaves the closures `left` as well.
    /// `first`: it makes module-level values for the first time. `gone`: a value may call a function that is gone.
    pub fn swapped(&mut self, left: Left, files: &[ReadFile], (first, gone): (bool, bool)) {
        self.first = first.then(Instant::now);
        self.gone = gone.then(|| (Instant::now(), Calls::NotAsked));
        let over = Some(Instant::now());
        (self.left.0).extend(left.0.into_iter().map(|old| Old { over, ..old }));
        self.files = files.to_vec();
        self.told = false;
    }

    /// The names of all closures that a swap of this process left.
    pub fn names(&self) -> Vec<String> {
        self.left.names()
    }

    /// A save came: the supervisor gave up what it made ready.
    pub fn saved(&mut self) {
        self.told = false;
        if let Some((_, calls @ Calls::Seen)) = &mut self.gone {
            *calls = Calls::Noted;
        }
    }

    fn patience(&self, asks: bool) -> Duration {
        self.patience.unwrap_or(match asks {
            true => PATIENCE_WITH_ONE_THAT_ASKS,
            false => PATIENCE,
        })
    }

    /// When to look the next time; `None`: there is nothing to look at.
    pub fn next_look(&self) -> Option<Duration> {
        let [first, told, later] = LOOKS;
        if let Some(since) = self.first.filter(|_| !self.broken && !self.told) {
            return Some(match since.elapsed() < PATIENCE {
                true => first,
                false => later,
            });
        }
        let called = (self.gone.filter(|_| !self.broken)).and_then(|(_, calls)| match calls {
            Calls::NotAsked => Some(told),
            Calls::Noted => Some(later),
            Calls::Seen => None,
        });
        let any = !self.left.0.is_empty() && !self.broken;
        let over = self.left.0.iter().any(|old| old.over.is_some());
        let values = any.then_some(match (over, self.told) {
            (_, true) => told,
            (true, _) => first,
            _ => later,
        });
        values.into_iter().chain(called).min()
    }

    /// Looks whether a function that is gone is called. `watch`: has its calls noted from now on; `runs`: one that was
    /// called since.
    pub fn look_at_gone(
        &mut self,
        now: Instant,
        watch: impl FnOnce(),
        runs: impl FnOnce() -> Option<String>,
        asks: bool,
    ) -> Option<Told> {
        let patience = self.patience(asks);
        let (since, calls) = self.gone.as_mut().filter(|_| !self.told)?;
        if *calls == Calls::NotAsked {
            // (A page drawn again lets go of its old functions by calling some.)
            if now.duration_since(*since) >= patience {
                watch();
                *calls = Calls::Noted;
            }
            return None;
        }
        let name = runs()?;
        *calls = Calls::Seen;
        self.told = true;
        Some(Told::Stale {
            reason: format!(
                "{} is gone, and its old code is still called",
                self.shown(&name)
            ),
            program: None,
        })
    }

    /// The function `name` (`ui/list::Row::{closure#2}`) as people know it: what it is called or is written in, and
    /// its file.
    fn shown(&self, name: &str) -> String {
        let (of, inside) = match name.split_once("::{closure#") {
            Some((of, _)) => (of, "a function in "),
            None => (name, ""),
        };
        let (module, item) = of.rsplit_once("::").unwrap_or(("", of));
        let file = match module {
            "" => self.root.clone(),
            module => format!("{module}.velt"),
        };
        format!("{inside}`{item}` ({file})")
    }

    /// Looks whether the program stands still for want of a value (`stopped`: why), which it `may` yet do.
    pub fn look_at_first(&mut self, stopped: Option<String>, may: bool) -> Option<Told> {
        self.first = self.first.filter(|_| may);
        let reason = stopped.filter(|_| self.first.is_some() && !self.told)?;
        self.told = true;
        Some(Told::Stale {
            reason,
            program: None,
        })
    }

    /// Looks at how many live (`living`): what the supervisor has to be told, if anything.
    pub fn look(&mut self, now: Instant, living: impl Fn(&str) -> u64, asks: bool) -> Option<Told> {
        for old in &mut self.left.0 {
            match living(&old.name) {
                0 => old.over = None,
                _ => old.over = old.over.or(Some(now)),
            }
        }
        // (A program that stands still gives none back, and what was called once may be again.)
        let seen = self.gone.is_some_and(|(_, calls)| calls == Calls::Seen);
        if self.told && (self.first.is_some() || seen) {
            return None;
        }
        // The one that has lived longest.
        let alive = self.left.0.iter().filter(|old| old.over.is_some());
        let Some(old) = alive.min_by_key(|old| old.over) else {
            return std::mem::take(&mut self.told).then_some(Told::NoneLeft);
        };
        let patience = self.patience(asks);
        let stays = |since| now.duration_since(since) >= patience;
        if self.told || !old.over.is_some_and(stays) {
            return None;
        }
        self.told = true;
        let reason = format!("{}, and one made before is still in use", old.shown);
        Some(Told::Stale {
            reason,
            program: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(name: &str) -> Old {
        Old {
            name: name.into(),
            makers: vec![],
            shown: format!("`{name}` captures something else now"),
            over: None,
        }
    }

    fn stale() -> Stale {
        let mut stale = Stale {
            patience: None,
            ..Stale::default()
        };
        stale.swapped(Left(vec![one("a"), one("b")]), &[], (false, false));
        stale
    }

    fn told(reason: &str) -> Option<Told> {
        Some(Told::Stale {
            reason: reason.into(),
            program: None,
        })
    }

    /// Also when none of them lives any more: a later version may lack what was made for them.
    #[test]
    fn what_every_swap_left_is_named() {
        let mut s = stale();
        assert_eq!(s.names(), ["a", "b"]);
        assert_eq!(s.look(Instant::now(), |_| 0, false), None);
        s.saved();
        s.swapped(Left(vec![one("c")]), &[], (false, false));
        assert_eq!(s.names(), ["a", "b", "c"]);
    }

    /// A program that is told of swaps makes its functions anew itself, and has longer for it.
    #[test]
    fn a_program_that_asks_has_three_seconds() {
        let mut s = stale();
        let start = Instant::now();
        assert_eq!(s.look(start, |_| 1, true), None);
        assert_eq!(s.look(start + PATIENCE * 2, |_| 1, true), None);
        assert!(s.look(start + PATIENCE * 4, |_| 1, true).is_some());
        let mut s = stale();
        assert_eq!(s.look(start, |_| 1, false), None);
        assert!(s.look(start + PATIENCE * 2, |_| 1, false).is_some());
    }

    #[test]
    fn those_that_end_within_a_second_are_not_spoken_of() {
        let mut s = stale();
        let start = Instant::now();
        assert_eq!(s.look(start, |_| 3, false), None);
        assert_eq!(s.look(start + PATIENCE / 2, |_| 0, false), None);
        // One that code of the version before makes later has its own second.
        assert_eq!(s.look(start + PATIENCE * 5, |_| 1, false), None);
        assert_eq!(s.look(start + PATIENCE * 6, |_| 0, false), None);
    }

    #[test]
    fn one_that_stays_asks_for_a_restart_and_calls_it_off_when_it_ends() {
        let mut s = stale();
        let late = Instant::now() + PATIENCE;
        let b = |name: &str| u64::from(name == "b");
        let said = "`b` captures something else now, and one made before is still in use";
        assert_eq!(s.look(late, b, false), told(said));
        // Said once.
        assert_eq!(s.look(late, b, false), None);
        assert_eq!(s.next_look(), Some(LOOKS[1]));
        assert_eq!(s.look(late, |_| 0, false), Some(Told::NoneLeft));
        assert_eq!(s.look(late, |_| 0, false), None);
        // A save gives up what was made ready. What was old before it is waited for no longer again; what it leaves is.
        assert_eq!(s.look(late, b, false), None);
        assert_eq!(s.look(late + PATIENCE, b, false), told(said));
        s.saved();
        s.swapped(Left(vec![one("c")]), &[], (false, false));
        assert_eq!(s.look(late + PATIENCE, b, false), told(said));
    }

    /// Whatever else is left: said once, again after a save, and not called off.
    #[test]
    fn a_program_that_stands_still_restarts() {
        let mut s = Stale::default();
        s.swapped(Left(vec![one("a")]), &[], (true, false));
        assert_eq!(s.next_look(), Some(LOOKS[0]));
        assert_eq!(s.look_at_first(None, true), None);
        let why = || Some("it threw".to_string());
        assert_eq!(s.look_at_first(why(), true), told("it threw"));
        assert_eq!(s.look_at_first(why(), true), None);
        assert_eq!(s.look(Instant::now(), |_| 0, false), None);
        s.saved();
        assert_eq!(s.look_at_first(why(), true), told("it threw"));
        // One that made them all needs no look.
        let mut s = Stale::default();
        s.swapped(Left::default(), &[], (true, false));
        assert_eq!(s.look_at_first(None, false), None);
        assert_eq!(s.next_look(), None);
    }

    #[test]
    fn nothing_is_looked_at_without_an_old_one() {
        assert_eq!(Stale::default().next_look(), None);
        assert_eq!(stale().next_look(), Some(LOOKS[0]));
    }

    /// The calls of functions that are gone: none is asked for before the program had its time, and one is said
    /// once, however many are called and however often, until the next save.
    #[test]
    fn a_function_that_is_gone_and_called_asks_for_a_restart_once() {
        let mut s = Stale {
            patience: None,
            root: "main.velt".into(),
            ..Stale::default()
        };
        s.swapped(Left::default(), &[], (false, true));
        let start = Instant::now();
        let never = || -> Option<String> { panic!("asked too early") };
        let mut watched = 0;
        assert_eq!(s.look_at_gone(start, || watched += 1, never, false), None);
        let late = start + PATIENCE * 2;
        assert_eq!(s.look_at_gone(late, || watched += 1, never, true), None);
        assert_eq!(s.look_at_gone(late, || watched += 1, never, false), None);
        assert_eq!(watched, 1);
        let look = |s: &mut Stale, name: Option<&str>| {
            let again = || panic!("noted already");
            s.look_at_gone(late, again, || name.map(String::from), false)
        };
        assert_eq!(look(&mut s, None), None);
        let said = "a function in `Row` (ui/list.velt) is gone, and its old code is still called";
        assert_eq!(look(&mut s, Some("ui/list::Row::{closure#2}")), told(said));
        assert_eq!(look(&mut s, Some("ui/list::Row::{closure#2}")), None);
        assert_eq!(s.look(late, |_| 0, false), None);
        assert_eq!(s.next_look(), None);
        s.saved();
        let said = "`tick` (main.velt) is gone, and its old code is still called";
        assert_eq!(look(&mut s, Some("tick")), told(said));
    }
}
