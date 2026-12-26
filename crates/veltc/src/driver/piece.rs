//! Std's functions made ahead: `velt cache warm` leaves what its programs compiled of std in a scope
//! of the kept functions' store that every program of this compiler, std and target opens, and only
//! reads (#7066). `VELT_PIECE=1`: a debug build takes them in place of lowering and compiling them.
//!
//! - One is there with all it asked about the program, and taken where this program gives the same
//!   answers (`kept_fns.rs`). Whether a program catches panics is one of the questions, so a
//!   function has a version for either.
//! - Only builds that `velt cache warm` starts write ([`MAKE`]), never a program's own build. What
//!   they write is [`belongs`]: std's functions that are nobody's instance.
//! - A program that answers one of a few questions otherwise than programs do takes none
//!   ([`Gate`], `velt_vir::gate_questions`).

use std::sync::Mutex;

use velt_vir::{Found, KeptAndMade, MadeFunction};

use super::kept_fns::lock;

/// Set by `velt cache warm` for the builds it starts.
pub(crate) const MAKE: &str = "VELT_PIECE_MAKE";
pub(super) const TAKE: &str = "VELT_PIECE";

/// Which build this is; `None`: neither makes nor takes them.
pub(super) fn wanted() -> Option<Gate> {
    let on = |name| std::env::var_os(name).is_some_and(|v| v == "1");
    let makes = on(MAKE);
    (makes || on(TAKE)).then(|| Gate {
        makes,
        state: Mutex::new(State::New),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    New,
    /// Being asked: an answer may need a function, which is lowered.
    Asking,
    Open,
    Shut,
}

/// Whether the program may take functions made ahead, asked once a pass.
pub(super) struct Gate {
    pub(super) makes: bool,
    state: Mutex<State>,
}

impl Gate {
    pub(super) fn start_pass(&self) {
        *lock(&self.state) = State::New;
    }

    pub(super) fn is_open(&self, ask: &mut dyn FnMut(&[u8]) -> Option<Vec<u8>>) -> bool {
        let state = *lock(&self.state);
        if state == State::New {
            *lock(&self.state) = State::Asking;
            // One without an answer is another program's than those that are meant.
            let open = velt_vir::gate_questions()
                .all(|(i, q)| ask(&q).is_some_and(|a| velt_vir::is_usual(i, &a)));
            *lock(&self.state) = if open { State::Open } else { State::Shut };
            return open;
        }
        state == State::Open
    }

    /// For a function that has no version here: only a build that makes them records it.
    pub(super) fn nothing<'k>(&self) -> Found<'k> {
        match self.makes && *lock(&self.state) == State::Open {
            true => Found::Nothing,
            false => Found::Never,
        }
    }
}

/// Questions whose answers go by the order a program was lowered in.
const BY_ORDER: &[&str] = &["number", "module_state"];

/// Is the function `made` one every program can have: std's, no instance of a generic function or
/// of one made for its caller's place, no `async` one, and asked nothing that goes by an order?
pub(super) fn belongs(made: &MadeFunction, out: &KeptAndMade) -> bool {
    let kind = |pair: u32| {
        let (question, _) = out.pairs[pair as usize];
        let text = &out.texts[question as usize];
        text.get(1..=usize::from(*text.first()?))
    };
    let by_order =
        |pair: &u32| kind(*pair).is_none_or(|k| BY_ORDER.iter().any(|o| o.as_bytes() == k));
    is_plain(&made.symbol) && made.frame.is_empty() && !made.asked.iter().any(by_order)
}

fn is_plain(symbol: &str) -> bool {
    // `_T1`: a type argument; `_L12`: the place of a call.
    let numbered = |mark: &str| {
        (symbol.match_indices(mark))
            .any(|(at, _)| symbol[at + mark.len()..].starts_with(|c: char| c.is_ascii_digit()))
    };
    symbol.starts_with("_V3std") && !symbol.contains('$') && !numbered("_T") && !numbered("_L")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stds_plain_functions() {
        assert!(is_plain("_V3stdP6cryptoP6sha256N11sha256Block"));
        assert!(is_plain("_V3stdP2fsP4syncN8readFile_LA"));
        assert!(!is_plain("_V4mainN3run"));
        assert!(!is_plain("_V3stdP7preludeN4push_T1_u8"));
        assert!(!is_plain("_V3stdP2fsN4readL_L3_12"));
        assert!(!is_plain("_V3stdP2fsN4read$poll"));
    }

    /// The questions are asked once a pass, and one other answer shuts it.
    #[test]
    fn a_program_that_is_another_takes_none() {
        let gate = Gate {
            makes: false,
            state: Mutex::new(State::New),
        };
        let mut asked = 0;
        // No answer at all.
        assert!(!gate.is_open(&mut |_| {
            asked += 1;
            None
        }));
        assert!(!gate.is_open(&mut |_| unreachable!("asked again")));
        assert_eq!(asked, 1);
        assert!(matches!(gate.nothing(), Found::Never));
        // Each says its usual one: as a number, no is 0 (velt_vir's keep/gate.rs).
        gate.start_pass();
        let usual = [1, 1, 1, 0, 0, 1, 1, 0, 0, 1];
        let mut n = 0;
        assert!(gate.is_open(&mut |_| {
            n += 1;
            Some(vec![0, usual[n - 1]])
        }));
        assert_eq!(n, usual.len());
        // The last one is another.
        gate.start_pass();
        n = 0;
        assert!(!gate.is_open(&mut |_| {
            n += 1;
            Some(vec![0, if n == usual.len() { 0 } else { usual[n - 1] }])
        }));
    }
}
