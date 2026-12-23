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

/// Function name `name` as a note may give it, which people paste into reports: without its type
/// arguments, and none for a function named with the spelling of a type, as both hold the string
/// literals of the program's types. `<top level>` is the name of a file's statements.
fn reported(name: &str) -> String {
    let args = name.match_indices('<').map(|(at, _)| at);
    let args = args
        .filter(|&at| !name[at..].starts_with("<top level>"))
        .min();
    let name = &name[..args.unwrap_or(name.len())];
    match name.contains(['"', '\'', '`']) {
        true => "a function without a name".to_string(),
        false => name.to_string(),
    }
}

#[cold]
fn note(mut place: Place) {
    place.name = reported(&place.name);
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

/// `catch_unwind` of `work` for who goes on without what panicked: its places are forgotten, or the
/// next report would give them.
pub fn caught<R>(work: impl FnOnce() -> R) -> std::thread::Result<R> {
    let done = catch_unwind(AssertUnwindSafe(work));
    if done.is_err() {
        take();
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileId;

    #[test]
    fn a_name_is_noted_without_types() {
        for (name, noted) in [
            ("lib/a::User.greet", "lib/a::User.greet"),
            ("pick<\"s3cret\", i64>$poll", "pick"),
            ("<top level>::{closure#0}", "<top level>::{closure#0}"),
            ("<top level>::f<\"s3cret\">", "<top level>::f"),
            ("{ a: \"s3cret\" }.text", "a function without a name"),
        ] {
            assert_eq!(reported(name), noted);
        }
    }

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
        let r = caught(|| noting(&mut 1, |_| panic!("ICE: y"), checking));
        assert!(r.is_err());
        assert_eq!(take(), [], "forgotten by who goes on");
    }
}
