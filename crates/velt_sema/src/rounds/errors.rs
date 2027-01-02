//! The errors of the rounds of a check: which last, whatever is turned off.

use velt_common::{Diagnostic, Span};

use crate::body;
use crate::ctx::Ctx;
use crate::generating::Checked;
use crate::object_copies::left_out;
use crate::ownership::{CALLED_ELSEWHERE, MUST_STAY, RUNS_ELSEWHERE};

/// An error by its place and message.
pub(crate) type Error = (Option<Span>, String);

/// Has `errors` one of `lasting`?
pub(super) fn have(errors: &[Error], lasting: &[Error]) -> bool {
    lasting.iter().any(|e| errors.contains(e))
}

/// The errors among `diags` that turning things off is not for: those that say nothing about what
/// is thrown, or an `any`. (Only a guess: a check with everything off decides.)
pub(crate) fn plain_errors(diags: &[Diagnostic]) -> Vec<Error> {
    let word = |c: char| !c.is_alphanumeric() && c != '_';
    let about = |text: &String| text.contains("throw") || text.split(word).any(|w| w == "any");
    let plain = |d: &&Diagnostic| !about(&d.message) && !d.notes.iter().any(about);
    errors_in(diags.iter().filter(plain))
}

/// What a check that ends in `cx` with the errors among `diags` gives:
/// [`Checked::Refused`] when each is one the program's own bodies had
/// before generated code was read (`Settled::of_bodies`). Code offered from an earlier build may be of
/// other types than the program has now, and a package's code in std's unit was checked before the
/// program: an error of a later pass may come from either, these don't.
pub(super) fn refused(cx: &Ctx, diags: &[Diagnostic]) -> Option<Checked> {
    let own = |e: &Error| {
        cx.settled_errors.of_bodies.contains(e) && e.0.is_some_and(|s| cx.of_program(s))
    };
    let errors = errors_of(diags);
    (!errors.is_empty() && errors.iter().all(own)).then_some(Checked::Refused)
}

/// The errors among `diags`, by place and message.
pub(crate) fn errors_of(diags: &[Diagnostic]) -> Vec<Error> {
    errors_in(diags.iter())
}

fn errors_in<'a>(diags: impl Iterator<Item = &'a Diagnostic>) -> Vec<Error> {
    (diags.filter(|d| d.is_error()))
        .map(|d| (d.labels.first().map(|l| l.span), d.message.clone()))
        .collect()
}

/// The errors of `early`, those of the first round, that `cx` reports too, whose error sets have
/// settled, when a check with errors is started over with less of what throws or converts
/// through `any` (`Ctx::without_proxy_fields`, `Ctx::without_any_calls`,
/// `Ctx::without_views_from_any`).
///
/// The sets only grow, from none in the first round to all of them in `cx`, and each check that
/// is started over has sets in between. So one of these errors that is also there with everything
/// off is there in each of those checks, however many they are, and the check with everything off
/// is the last one of them: its errors are the program's.
pub(super) fn lasting_errors(cx: &Ctx, early: Vec<Error>) -> Vec<Error> {
    // (With one error type nothing is started over for what throws: `starts_over_with_errors`.)
    let throws = !crate::throws::common::common().types
        && (cx.fn_sites.proxy_fields_on() || cx.any_calls_flagged());
    let starts_over = throws || cx.without_views_from_any().is_some();
    if !starts_over {
        return vec![];
    }
    let now = &cx.body_errors;
    // A retry (kept literals, `f32`s, left out fields) gives values other types.
    let retried = body::kept_literals::retries::may_ask(cx) || left_out::may_retry(cx);
    (early.into_iter())
        .filter(|e| now.contains(e) && !(retried && of_value_types(&e.1)))
        .collect()
}

/// May the error `message` come from the type of a value? Not one about a name that isn't there
/// or something Velt doesn't have.
fn of_value_types(message: &str) -> bool {
    !message.starts_with("cannot find ") && !message.contains("not supported yet")
}

/// Are the errors among `diags`, one or more, all about what crosses to another thread?
pub(super) fn of_threads(diags: &[Diagnostic]) -> bool {
    all_say(diags, &[MUST_STAY, RUNS_ELSEWHERE])
}

/// Are the errors among `diags`, one or more, all of those that no type of a literal takes away: a change that
/// would be made on another thread?
pub(super) fn of_no_literal(diags: &[Diagnostic]) -> bool {
    all_say(diags, &[MUST_STAY, RUNS_ELSEWHERE, CALLED_ELSEWHERE])
}

fn all_say(diags: &[Diagnostic], words: &[&str]) -> bool {
    let about = |d: &Diagnostic| words.iter().any(|a| d.message.contains(a));
    let mut errors = diags.iter().filter(|d| d.is_error()).peekable();
    errors.peek().is_some() && errors.all(about)
}

#[cfg(test)]
mod tests {
    use velt_common::{Diagnostic, Span};

    use super::of_threads;
    use crate::ownership::{MUST_STAY, RUNS_ELSEWHERE};

    #[test]
    fn errors_about_threads_are_known_when_they_are_the_only_ones() {
        let error = |text: &str| Diagnostic::error(format!("this {text}"), Span::default());
        let (stay, runs) = (error(MUST_STAY), error(RUNS_ELSEWHERE));
        let other = error("mismatched types");
        assert!(of_threads(&[stay.clone(), runs]));
        assert!(!of_threads(&[stay, other]) && !of_threads(&[]));
    }
}
