//! A function's body, which may be left out: a finished unit of std or of packages keeps its
//! functions' declarations without their bodies (velt_sema `units/codec/ast_refs.rs`), and a walk of
//! such a function would find nothing where the source has something.

use std::ops::{Deref, DerefMut};
use std::panic::Location;
use std::sync::Mutex;

use super::Block;
use velt_common::Span;

/// The body of a function: its [`Block`], which it gives by `Deref`, so that no code gets to the
/// statements of one that was left out without its being told ([`Body::left_out`]).
#[derive(Clone)]
pub struct Body {
    /// Where the body is, also of one that was left out.
    pub span: Span,
    block: Block,
    /// The name of the function it was left out of.
    left_out: Option<Box<str>>,
}

impl Body {
    /// The body of function `name` at `span`, left out. Whoever asks for its statements stops a debug
    /// compiler; a released one notes it ([`take_left_out_read`]) and gives an empty block, and the
    /// answer made of it is thrown away with the check.
    pub fn left_out(name: &str, span: Span) -> Body {
        Body {
            left_out: Some(name.into()),
            ..Block {
                stmts: vec![],
                span,
            }
            .into()
        }
    }

    /// Its block, taken.
    #[track_caller]
    pub fn into_block(self) -> Block {
        _ = &*self;
        self.block
    }

    /// The name of the function this body was left out of, if it was.
    pub fn left_out_of(&self) -> Option<&str> {
        self.left_out.as_deref()
    }
}

impl From<Block> for Body {
    fn from(block: Block) -> Body {
        Body {
            span: block.span,
            block,
            left_out: None,
        }
    }
}

/// As its block.
impl std::fmt::Debug for Body {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.left_out {
            Some(name) => write!(f, "LeftOut({name:?})"),
            None => self.block.fmt(f),
        }
    }
}

impl Deref for Body {
    type Target = Block;

    #[inline]
    #[track_caller]
    fn deref(&self) -> &Block {
        if let Some(name) = &self.left_out {
            asked(name, Location::caller(), cfg!(debug_assertions));
        }
        &self.block
    }
}

impl DerefMut for Body {
    #[inline]
    #[track_caller]
    fn deref_mut(&mut self) -> &mut Block {
        if let Some(name) = &self.left_out {
            asked(name, Location::caller(), cfg!(debug_assertions));
        }
        &mut self.block
    }
}

/// The first read of a left-out body since [`take_left_out_read`]. Of the process, as a check runs on
/// threads of its own.
static READ: Mutex<Option<String>> = Mutex::new(None);

/// The body left out of `name` was asked for at `by`: `stop` ends the compiler.
#[cold]
fn asked(name: &str, by: &Location, stop: bool) {
    let what = format!(
        "the body of `{name}`, which its unit left out, is read at {}:{}",
        by.file(),
        by.line()
    );
    if stop {
        panic!("ICE: {what}");
    }
    note_left_out_read(what);
}

/// Notes `what`, a read of a left-out body, as a released compiler does (public for the test of what a
/// driver makes of it).
#[doc(hidden)]
pub fn note_left_out_read(what: String) {
    let mut read = READ.lock().unwrap_or_else(|e| e.into_inner());
    read.get_or_insert(what);
}

/// Which left-out body was read since the last call, and where, if one was: what the check made of it
/// is wrong.
pub fn take_left_out_read() -> Option<String> {
    READ.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::FileId;

    fn left_out() -> Body {
        Body::left_out("Map.get", Span::new(FileId(0), 3, 9))
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "ICE: the body of `Map.get`, which its unit left out")]
    fn a_left_out_body_is_not_walked() {
        assert!(left_out().stmts.is_empty());
    }

    /// The one test here that notes a read: the note is the process's.
    #[test]
    fn a_read_is_noted_once_with_its_place_from_any_thread() {
        let by = Location::caller();
        std::thread::spawn(move || asked("f", by, false))
            .join()
            .unwrap();
        asked("g", by, false);
        let said = take_left_out_read().expect("noted");
        assert!(said.contains("`f`") && said.contains("body.rs"), "{said}");
        assert_eq!(take_left_out_read(), None);
        // A released compiler goes on with an empty block.
        #[cfg(not(debug_assertions))]
        {
            assert!(left_out().stmts.is_empty());
            assert!(take_left_out_read().is_some_and(|what| what.contains("`Map.get`")));
        }
    }

    #[test]
    fn its_place_and_its_function_are_no_read() {
        let b = left_out();
        assert_eq!((b.span.lo, b.left_out_of()), (3, Some("Map.get")));
        assert_eq!(left_out().clone().left_out_of(), Some("Map.get"));
    }
}
