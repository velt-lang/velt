//! Work that may be told to stop while it runs. The editor's server and `velt dev` check a text in the
//! process they live in, which can't be ended for it: when a newer text comes, the check is told to
//! stop by a [`Token`] and leaves at the next [`point`], between two rounds, passes or functions.
//!
//! It leaves by unwinding with a payload of its own, which is no internal error and prints nothing:
//! what the work made goes as it does when a panic goes through it, and who started it gets `None`
//! ([`until`]). Work on more threads takes the token along ([`token`], [`go_on`]).
//!
//! Work with a thread of its own may stand still at the point instead, with all it has, and go on from
//! there later ([`Pause`]).

mod pause;

pub use pause::Pause;

use std::any::Any;
use std::cell::RefCell;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe, Location};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

/// Tells work to stop. Its copies tell the same work.
#[derive(Clone, Debug)]
pub struct Token {
    points: Arc<AtomicUsize>,
    /// Set by somebody the work gives way to, who may take it back once this work has left.
    flag: Option<Arc<AtomicBool>>,
    /// Where it stands still instead of leaving.
    pause: Option<Arc<Pause>>,
}

/// [`Token`]: no one told the work to stop.
const GOES_ON: usize = usize::MAX;

impl Default for Token {
    fn default() -> Token {
        Token::after(GOES_ON)
    }
}

impl Token {
    /// For tests: a token that stops the work at its point number `points`, the first being 0.
    pub fn after(points: usize) -> Token {
        Token {
            points: Arc::new(AtomicUsize::new(points)),
            flag: None,
            pause: None,
        }
    }

    /// This token, whose work stands still at `pause` where it is told to stop.
    pub fn standing_at(self, pause: Arc<Pause>) -> Token {
        Token {
            pause: Some(pause),
            ..self
        }
    }

    /// A token that stops the work as long as `flag` is set.
    pub fn watching(flag: Arc<AtomicBool>) -> Token {
        Token {
            flag: Some(flag),
            ..Token::default()
        }
    }

    /// Stop the work at its next point.
    pub fn give_up(&self) {
        self.points.store(0, Ordering::Relaxed);
    }

    /// Was the work told to stop?
    pub fn is_given_up(&self) -> bool {
        self.left() == 0 || self.is_flagged()
    }

    fn is_flagged(&self) -> bool {
        (self.flag.as_ref()).is_some_and(|f| f.load(Ordering::Relaxed))
    }

    /// How many points are left before the work stops.
    pub fn left(&self) -> usize {
        self.points.load(Ordering::Relaxed)
    }

    /// One more point: is the work to stop there?
    fn stops(&self) -> bool {
        if self.is_flagged() {
            return true;
        }
        let left = self
            .points
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n != GOES_ON && n != 0).then(|| n - 1)
            });
        left == Err(0)
    }
}

/// What a panic of work that was told to stop carries.
struct GivenUp;

thread_local! {
    /// What tells this thread's work to stop.
    static NOW: RefCell<Option<Token>> = const { RefCell::new(None) };
}

/// `work` on this thread, which `token` may tell to stop: `None` once it left for that. The places
/// it was at then are forgotten (`crate::ice`).
pub fn until<T>(token: &Token, work: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(|| go_on(Some(token.clone()), work))) {
        Ok(done) => Some(done),
        Err(panic) if is_given_up(&*panic) => {
            crate::ice::take();
            None
        }
        Err(panic) => resume_unwind(panic),
    }
}

/// `work` told to stop by `token`, that of the thread it is a part of ([`token`]).
pub fn go_on<T>(token: Option<Token>, work: impl FnOnce() -> T) -> T {
    /// Puts back what was there before, also when `work` panics.
    struct Back(Option<Token>);
    impl Drop for Back {
        fn drop(&mut self) {
            NOW.with(|n| *n.borrow_mut() = self.0.take());
        }
    }
    let _back = Back(NOW.with(|n| n.replace(token)));
    work()
}

/// What tells this thread's work to stop: for a thread that takes it over while this one waits.
pub fn token() -> Option<Token> {
    NOW.with(|n| n.borrow().clone())
}

/// What tells this thread's work to stop, for several threads that share a part of it: nothing where it
/// stands still instead, which one thread alone can do for all.
pub fn shared_token() -> Option<Token> {
    token().filter(|t| t.pause.is_none())
}

/// A place the work may stop at: nothing is half done here that anyone would read later, and nothing
/// is held that others wait for or fill.
#[track_caller]
pub fn point() {
    // (Code that runs as a panic goes through can't start another.)
    if std::thread::panicking() {
        return;
    }
    // (Not in the closure: that has a place of its own.)
    let here = Location::caller();
    let pause = NOW.with(|n| {
        let now = n.borrow();
        let token = now.as_ref()?;
        let stops = match &token.pause {
            Some(pause) => pause.is_over() || token.stops() || pause.steps_at(here),
            None => token.stops(),
        };
        stops.then(|| token.pause.clone())
    });
    match pause {
        None => {}
        Some(Some(pause)) if pause.stand() => {}
        Some(_) => resume_unwind(Box::new(GivenUp)),
    }
}

/// Is `panic` that of work that was told to stop?
pub fn is_given_up(panic: &(dyn Any + Send)) -> bool {
    panic.is::<GivenUp>()
}

/// Was this thread's work told to stop? A panic that goes through it now is likely of that.
pub fn stopping() -> bool {
    token().is_some_and(|t| t.is_given_up())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many points of ten the work of `token` gets through.
    fn passed(token: &Token) -> (Option<()>, usize) {
        let mut passed = 0;
        let done = until(token, || {
            for _ in 0..10 {
                point();
                passed += 1;
            }
        });
        (done, passed)
    }

    #[test]
    fn work_stops_at_the_next_point_once_told() {
        let token = Token::default();
        assert_eq!(passed(&token), (Some(()), 10));
        assert!(!token.is_given_up());
        assert_eq!(passed(&Token::after(0)), (None, 0));
        assert_eq!(passed(&Token::after(7)), (None, 7));
        let token = Token::after(100);
        assert_eq!(passed(&token), (Some(()), 10));
        assert_eq!(token.left(), 90);
        token.give_up();
        assert_eq!(passed(&token), (None, 0));
        // Nothing tells the thread's work any more.
        point();
        assert!(!stopping());
    }

    #[test]
    fn work_leaves_as_long_as_the_flag_it_watches_is_set() {
        let flag = Arc::new(AtomicBool::new(false));
        let token = Token::watching(flag.clone());
        assert_eq!(passed(&token), (Some(()), 10));
        flag.store(true, Ordering::Relaxed);
        assert!(token.is_given_up());
        assert_eq!(passed(&token), (None, 0));
        flag.store(false, Ordering::Relaxed);
        assert_eq!(passed(&token), (Some(()), 10));
    }

    #[test]
    fn another_thread_goes_on_with_the_token() {
        let token = Token::after(3);
        let done = until(&token, || {
            let token = super::token();
            let part = std::thread::spawn(move || go_on(token, || (0..10).for_each(|_| point())));
            part.join().unwrap_or_else(|panic| resume_unwind(panic))
        });
        assert_eq!(done, None);
    }

    #[test]
    fn a_panic_of_its_own_goes_on() {
        let token = Token::default();
        let r = catch_unwind(|| until(&token, || std::panic::resume_unwind(Box::new("ICE: x"))));
        let panic = r.map(|_: Option<()>| ()).expect_err("it went on");
        assert!(!is_given_up(&*panic));
        assert!(token.left() == GOES_ON && NOW.with(|n| n.borrow().is_none()));
    }
}
