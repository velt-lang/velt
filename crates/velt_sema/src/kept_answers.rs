//! The finding of what the passes over a kept check answer (`crate::kept_rules`), between saves. In a
//! large program that takes longer than the time from one save to the next: it has a thread of its own,
//! which stands still where it is while a save is checked, and goes on after it.
//!
//! A save changes nothing it reads: it works on a copy of the kept context, as a reload does, and none
//! of them writes the kept one. Its answers are taken when all are there, never before. A kept check
//! that goes (the program was checked anew) ends it first.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::kept_rules::{Rules, Waiting};
use velt_common::give_up::{until, Pause, Token};

/// `None` where no reload can go by them.
type Answers = Option<Rc<Rules<'static>>>;

/// The answers of a kept check, or how far their finding is. Declared before what the context borrows,
/// so that it is dropped first.
#[derive(Default)]
pub(crate) struct Finding(RefCell<Stage>);

#[derive(Default)]
enum Stage {
    /// Not begun.
    #[default]
    Asked,
    On(Work),
    Found(Answers, Took),
    /// It panicked, and would again: left be.
    Failed,
}

/// How long the finding of the answers ran, and how often it stood still for a save.
#[derive(Clone, Copy, Debug, Default)]
pub struct Took {
    pub time: Duration,
    pub stood: usize,
}

/// What two threads that take turns give each other.
struct Handed<T>(T);

// SAFETY: a context and the answers share `Rc`s and cells with the kept context. Only one of the two threads
// that have them runs at a time (`Pause`, whose lock passes on what the other wrote): the one that asks
// waits until the work stands still or has left, and the work doesn't go on before it is told.
unsafe impl<T> Send for Handed<T> {}

/// A copy of a kept context, and what the last round of its check began with.
type Begun = (Ctx<'static>, Assumed);

impl Handed<Begun> {
    // A method, so that the closure captures the wrapper, not its field.
    fn answers(self) -> Handed<Answers> {
        let (cx, assumed) = self.0;
        Handed(crate::kept_rules::of(cx, &assumed))
    }
}

/// The thread that finds them.
struct Work {
    pause: Arc<Pause>,
    /// `None` of a thread that was told to leave.
    thread: Option<JoinHandle<Option<Handed<Answers>>>>,
    took: Took,
}

impl Work {
    /// Begins on a copy of the kept context, and stands still at `pause` as long as `waiting` is
    /// set. `None` without a thread.
    fn start(begun: Begun, waiting: &Waiting, pause: Pause) -> Option<Work> {
        /// Says that the work has left, also when it panics.
        struct Leaves(Arc<Pause>);
        impl Drop for Leaves {
            fn drop(&mut self) {
                self.0.left();
            }
        }
        let pause = Arc::new(pause);
        let token = Token::watching(waiting.clone()).standing_at(pause.clone());
        let (leaves, handed) = (Leaves(pause.clone()), Handed(begun));
        let thread = std::thread::Builder::new()
            .name("velt-sema".into())
            .stack_size(crate::SEMA_STACK_BYTES)
            .spawn(move || {
                let _leaves = leaves;
                until(&token, move || handed.answers())
            })
            .ok()?;
        Some(Work {
            pause,
            thread: Some(thread),
            took: Took::default(),
        })
    }

    /// Lets it run until it stands still again (`None`) or has left.
    fn go_on(&mut self) -> Option<Answers> {
        let began = Instant::now();
        self.pause.go_on();
        let left = self.pause.wait();
        self.took.time += began.elapsed();
        if !left {
            self.took.stood += 1;
            return None;
        }
        match self.thread.take()?.join() {
            Ok(found) => Some(found?.0),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        self.pause.end();
        if let Some(thread) = self.thread.take() {
            // (What it says of a panic it has said.)
            _ = thread.join();
        }
    }
}

impl Finding {
    /// What the passes answer, once that is found.
    pub(crate) fn found(&self) -> Answers {
        match &*self.0.borrow() {
            Stage::Found(answers, _) => answers.clone(),
            _ => None,
        }
    }

    /// Was all found, and how long did it take?
    pub(crate) fn took(&self) -> Option<Took> {
        match &*self.0.borrow() {
            Stage::Found(_, took) => Some(*took),
            _ => None,
        }
    }

    /// Finds what the passes over `kept` answer, unless that is done: begins, or goes on where it stood,
    /// and comes back when all is found or when somebody waits (`waiting`). `pause`: where a new one stands.
    pub(crate) fn go_on(
        &self,
        (kept, assumed): (&Ctx<'static>, &Assumed),
        waiting: &Waiting,
        pause: Pause,
    ) {
        if !waiting.load(std::sync::atomic::Ordering::Relaxed) {
            self.go_on_or(|| Work::start((kept.clone(), assumed.clone()), waiting, pause));
        }
    }

    fn go_on_or(&self, start: impl FnOnce() -> Option<Work>) {
        let mut stage = self.0.borrow_mut();
        // (What stays when one of these panics.)
        let mut work = match std::mem::replace(&mut *stage, Stage::Failed) {
            Stage::Asked => match start() {
                Some(work) => work,
                None => {
                    *stage = Stage::Asked;
                    return;
                }
            },
            Stage::On(work) => work,
            done => {
                *stage = done;
                return;
            }
        };
        *stage = match work.go_on() {
            Some(mut answers) => {
                // (Nobody else has them yet.)
                if let Some(rules) = answers.as_mut().and_then(Rc::get_mut) {
                    rules.settle();
                }
                Stage::Found(answers, work.took)
            }
            None => Stage::On(work),
        };
    }

    /// Ends one that stands still, with all it holds. The next [`Self::go_on`] begins anew.
    pub(crate) fn stop(&self) {
        let mut stage = self.0.borrow_mut();
        if matches!(*stage, Stage::On(_)) {
            *stage = Stage::Asked;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finding_that_panics_is_not_begun_again() {
        let finding = Finding::default();
        let (mut begun, mut failed) = (0, vec![]);
        for _ in 0..3 {
            let run = std::panic::AssertUnwindSafe(|| {
                finding.go_on_or(|| {
                    begun += 1;
                    let pause = Arc::new(Pause::default());
                    pause.left();
                    Some(Work {
                        pause,
                        thread: Some(std::thread::spawn(|| panic!("a pass"))),
                        took: Took::default(),
                    })
                })
            });
            failed.push(std::panic::catch_unwind(run).is_err());
        }
        assert_eq!((begun, failed), (1, vec![true, false, false]));
    }
}
