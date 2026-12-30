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

impl Handed<Ctx<'static>> {
    // A method, so that the closure captures the wrapper, not its field.
    fn answers(self) -> Handed<Answers> {
        Handed(crate::kept_rules::of(self.0))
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
    /// Begins on `cx`, a copy of the kept context, and stands still at `pause` as long as `waiting` is
    /// set. `None` without a thread.
    fn start(cx: Ctx<'static>, waiting: &Waiting, pause: Pause) -> Option<Work> {
        /// Says that the work has left, also when it panics.
        struct Leaves(Arc<Pause>);
        impl Drop for Leaves {
            fn drop(&mut self) {
                self.0.left();
            }
        }
        let pause = Arc::new(pause);
        let token = Token::watching(waiting.clone()).standing_at(pause.clone());
        let (leaves, handed) = (Leaves(pause.clone()), Handed(cx));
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
    pub(crate) fn go_on(&self, kept: &Ctx<'static>, waiting: &Waiting, pause: Pause) {
        if waiting.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let mut stage = self.0.borrow_mut();
        let mut work = match std::mem::take(&mut *stage) {
            Stage::Asked => match Work::start(kept.clone(), waiting, pause) {
                Some(work) => work,
                None => return,
            },
            Stage::On(work) => work,
            found @ Stage::Found(..) => {
                *stage = found;
                return;
            }
        };
        *stage = match work.go_on() {
            Some(answers) => Stage::Found(answers, work.took),
            None => Stage::On(work),
        };
    }
}
