//! Work on a thread of its own that stands still while somebody else needs what it uses.

use std::collections::HashSet;
use std::panic::Location;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// Where a thread and the one it works for take turns, so that both may use what neither may share: only
/// one of them runs from the first [`Self::wait`] on. The work has its turn until it stands still at a
/// [`point`](super::point) or has [left](Self::left), then the other one, until it lets the work
/// [go on](Self::go_on).
#[derive(Debug, Default)]
pub struct Pause {
    turn: Mutex<Turn>,
    changed: Condvar,
    /// The work isn't wanted any more.
    over: AtomicBool,
    /// For tests: where it stands though nobody asks.
    steps: Option<Mutex<Steps>>,
}

#[derive(Debug, Default, PartialEq)]
enum Turn {
    /// The work runs.
    #[default]
    Runs,
    /// The work stands still.
    Stands,
    /// The work has left.
    Left,
}

#[derive(Debug)]
struct Steps {
    seen: HashSet<&'static Location<'static>>,
    every: usize,
    points: usize,
}

impl Pause {
    /// For tests: the work stands still at each point of the source the first time it comes there, and
    /// at one of `every` points besides.
    pub fn at_each_place(every: usize) -> Pause {
        Pause {
            steps: Some(Mutex::new(Steps {
                seen: HashSet::new(),
                every,
                points: 0,
            })),
            ..Pause::default()
        }
    }

    fn turn(&self) -> MutexGuard<'_, Turn> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn give(&self, to: Turn) {
        *self.turn() = to;
        self.changed.notify_all();
    }

    fn wait_while(&self, is: Turn) -> MutexGuard<'_, Turn> {
        (self.changed.wait_while(self.turn(), |turn| *turn == is))
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The work stands here until it may go on; `false`: it isn't wanted any more.
    pub(super) fn stand(&self) -> bool {
        if !self.is_over() {
            self.give(Turn::Stands);
            drop(self.wait_while(Turn::Stands));
        }
        !self.is_over()
    }

    pub(super) fn is_over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }

    /// Is this point one the test asked for?
    pub(super) fn steps_at(&self, place: &'static Location<'static>) -> bool {
        self.steps.as_ref().is_some_and(|steps| {
            let mut steps = steps.lock().unwrap_or_else(PoisonError::into_inner);
            steps.points += 1;
            steps.seen.insert(place) || steps.points.is_multiple_of(steps.every)
        })
    }

    /// The work has left: the last thing it does with what both use comes before.
    pub fn left(&self) {
        self.give(Turn::Left);
    }

    /// Waits until the work stands still (`false`) or has left.
    pub fn wait(&self) -> bool {
        *self.wait_while(Turn::Runs) == Turn::Left
    }

    /// Lets work that stands still go on.
    pub fn go_on(&self) {
        let mut turn = self.turn();
        if *turn == Turn::Stands {
            *turn = Turn::Runs;
            self.changed.notify_all();
        }
    }

    /// Work that stands still leaves from where it is, and none stands any more.
    pub fn end(&self) {
        self.over.store(true, Ordering::Relaxed);
        self.go_on();
    }
}

#[cfg(test)]
mod tests {
    use super::super::{point, until, Token};
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    /// Starts work of ten points that `flag` stops, and counts them in the second.
    fn work(
        flag: &Arc<AtomicBool>,
        pause: &Arc<Pause>,
    ) -> (std::thread::JoinHandle<Option<()>>, Arc<AtomicUsize>) {
        let token = Token::watching(flag.clone()).standing_at(pause.clone());
        let (pause, passed) = (pause.clone(), Arc::new(AtomicUsize::new(0)));
        let count = passed.clone();
        let thread = std::thread::spawn(move || {
            let done = until(&token, || {
                // At two places.
                for _ in 0..5 {
                    point();
                    count.fetch_add(1, Ordering::Relaxed);
                    point();
                    count.fetch_add(1, Ordering::Relaxed);
                }
            });
            pause.left();
            done
        });
        (thread, passed)
    }

    #[test]
    fn it_stands_as_long_as_somebody_waits_and_goes_on_from_there() {
        let (flag, pause) = (Arc::new(AtomicBool::new(true)), Arc::default());
        let (thread, passed) = work(&flag, &pause);
        assert!(!pause.wait());
        assert_eq!(passed.load(Ordering::Relaxed), 0);
        // Taking the flag back isn't enough: the other one still has its turn.
        flag.store(false, Ordering::Relaxed);
        assert!(!pause.wait());
        assert_eq!(passed.load(Ordering::Relaxed), 0);
        pause.go_on();
        assert!(pause.wait());
        assert_eq!(thread.join().unwrap(), Some(()));
        assert_eq!(passed.load(Ordering::Relaxed), 10);
    }

    #[test]
    fn it_leaves_from_where_it_stands_when_it_is_over() {
        let (flag, pause) = (Arc::new(AtomicBool::new(true)), Arc::default());
        let (thread, passed) = work(&flag, &pause);
        assert!(!pause.wait());
        flag.store(false, Ordering::Relaxed);
        pause.end();
        assert!(pause.wait());
        assert_eq!(thread.join().unwrap(), None);
        assert_eq!(passed.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_test_has_it_stand_at_each_place_once_and_at_some_points() {
        let (flag, pause) = (Arc::default(), Arc::new(Pause::at_each_place(4)));
        let (thread, passed) = work(&flag, &pause);
        let mut at = vec![];
        while !pause.wait() {
            at.push(passed.load(Ordering::Relaxed));
            pause.go_on();
        }
        assert_eq!(at, [0, 1, 3, 7]);
        assert_eq!(thread.join().unwrap(), Some(()));
    }

    #[test]
    fn work_shared_by_threads_does_not_stand() {
        let token = Token::default().standing_at(Arc::default());
        super::super::go_on(Some(token), || {
            assert!(super::super::token().is_some());
            assert!(super::super::shared_token().is_none());
        });
        let shared = super::super::go_on(Some(Token::after(0)), super::super::shared_token);
        assert!(shared.is_some_and(|t| t.is_given_up()));
    }
}
