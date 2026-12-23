//! Lowering that refuses instead of failing (`refusing`): a build by units (velt_sema `units`)
//! lowers a program whose std functions the check's walk didn't reach are stubs, and where the
//! walk misses a function lowering needs, lowering meets something no checked program has (a
//! stub it must call, a throw in a function without an error type). Such a build is lowered
//! again from a whole-program check (veltc `driver`), never an internal compiler error.

use std::cell::Cell;

/// Why a [`refusing`] lowering stopped: the internal error it met.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}

/// `f`, a lowering on this thread, with its internal errors (`ICE:`) a [`Refusal`]: `Err` where
/// one stopped it, printing nothing. Any other panic goes on as it was.
pub fn refusing<T>(f: impl FnOnce() -> T) -> Result<T, Refusal> {
    let was = ON.with(|on| on.replace(true));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    ON.with(|on| on.set(was));
    match r {
        Ok(x) => Ok(x),
        Err(payload) => match payload.downcast::<Refusal>() {
            Ok(refusal) => {
                velt_common::ice::take();
                Err(*refusal)
            }
            Err(other) => std::panic::resume_unwind(other),
        },
    }
}

/// An internal error of lowering: in a [`refusing`] lowering, unwinds to it with a [`Refusal`]
/// (no panic message: `resume_unwind` skips the panic hook); otherwise a panic `ICE: msg`.
pub(crate) fn ice(msg: impl std::fmt::Display) -> ! {
    if ON.with(Cell::get) {
        std::panic::resume_unwind(Box::new(Refusal(msg.to_string())));
    }
    panic!("ICE: {msg}")
}

/// In a [`refusing`] lowering, stop it with a [`Refusal`] for `msg`; otherwise go on. For what
/// only a build by units lacks, where a whole-program lowering has its own answer (a program
/// without `Proxy` makes no views).
pub(crate) fn refuse(msg: impl std::fmt::Display) {
    if ON.with(Cell::get) {
        std::panic::resume_unwind(Box::new(Refusal(msg.to_string())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_internal_error_in_a_refusing_lowering_is_its_refusal() {
        let r: Result<(), Refusal> = refusing(|| ice("a stub reached"));
        assert_eq!(r, Err(Refusal("a stub reached".into())));
        // Off again after it.
        assert!(std::panic::catch_unwind(|| ice("x")).is_err());
        assert!(!ON.with(Cell::get));
    }

    #[test]
    fn a_refusal_stops_only_a_refusing_lowering() {
        let r: Result<(), Refusal> = refusing(|| refuse("no view maker"));
        assert_eq!(r, Err(Refusal("no view maker".into())));
        // Outside one it goes on.
        refuse("x");
        assert!(!ON.with(Cell::get));
    }

    #[test]
    fn a_refusing_lowering_that_ends_gives_its_value() {
        assert_eq!(refusing(|| 7), Ok(7));
    }

    #[test]
    fn another_panic_in_a_refusing_lowering_goes_on() {
        let r = std::panic::catch_unwind(|| refusing(|| panic!("not an ice")));
        assert!(r.is_err());
        assert!(!ON.with(Cell::get));
    }
}
