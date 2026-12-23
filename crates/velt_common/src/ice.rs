//! Where in the program the compiler was when it stopped with an internal error (`ICE: …`): a stage
//! says which function it works on ([`noting`]) and at which statement it is ([`at`]), and a panic
//! notes them as it unwinds. Without a panic that costs a call and a test of the thread's state.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};

use crate::Span;

/// What a stage was working on when a panic went through it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// `checking`, `lowering`, …
    pub doing: &'static str,
    /// The function's name, or its symbol; empty for a part of the function named next.
    pub name: String,
    /// Where it is written; [`Span::DUMMY`] when the stage doesn't know.
    pub span: Span,
}

/// The places the last panics went through, the innermost first.
static PLACES: Mutex<Vec<Place>> = Mutex::new(Vec::new());

/// The most places kept: enough for the innermost ones of a deep recursion.
const MOST: usize = 256;

/// `work` on `on`; a panic of it notes the `place` it was at, and goes on.
pub fn noting<T: ?Sized, R>(
    on: &mut T,
    work: impl FnOnce(&mut T) -> R,
    place: impl FnOnce(&T) -> Place,
) -> R {
    match catch_unwind(AssertUnwindSafe(|| work(on))) {
        Ok(r) => r,
        Err(panic) => {
            note(place(on));
            resume_unwind(panic)
        }
    }
}

/// The guard of [`at`].
pub struct At(Span);

/// From here to the end of the guard, the compiler is at `span`, a part of the function a
/// [`noting`] around it names.
#[must_use = "the part ends where the guard is dropped"]
pub fn at(span: Span) -> At {
    At(span)
}

impl Drop for At {
    fn drop(&mut self) {
        if std::thread::panicking() {
            note(Place {
                doing: "",
                name: String::new(),
                span: self.0,
            });
        }
    }
}

#[cold]
fn note(place: Place) {
    let mut places = PLACES.lock().unwrap_or_else(PoisonError::into_inner);
    if places.len() < MOST {
        places.push(place);
    }
}

/// The places the last panics went through, the innermost first, which are forgotten: by who
/// reports a panic, and by who catches one and goes on.
pub fn take() -> Vec<Place> {
    std::mem::take(&mut *PLACES.lock().unwrap_or_else(PoisonError::into_inner))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileId;

    /// One test: the places are the process's.
    #[test]
    fn a_panic_notes_what_it_unwinds_through() {
        let span = |lo| Span::new(FileId(0), lo, lo + 1);
        let place = |doing, name: &str, span| Place {
            doing,
            name: name.into(),
            span,
        };
        let checking = |n: &u32| place("checking", &format!("f{n}"), span(1));
        assert_eq!(noting(&mut 1, |n| *n + 1, checking), 2);
        let r = catch_unwind(|| {
            noting(
                &mut 1,
                |n| {
                    *n += 1;
                    drop(at(span(2)));
                    let _here = at(span(3));
                    panic!("ICE: x");
                },
                checking,
            )
        });
        assert!(r.is_err());
        let found = [place("", "", span(3)), place("checking", "f2", span(1))];
        assert_eq!(take(), found);
        assert_eq!(take(), []);
    }
}
