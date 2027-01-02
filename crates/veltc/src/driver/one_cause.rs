//! Errors of one cause, said as one. What a program sends to another thread may hold, by its type, any
//! closure the program puts in such a value. So one `spawn` can refuse a hundred closures, each where it
//! is written and none where the program would be changed. The command line says those as one error, at
//! the line that sends, with a line for each closure. (An editor has each in its own place, as the
//! check reports them.)

use std::borrow::Cow;
use std::collections::HashMap;

use velt_common::{Diagnostic, Span};

/// What each of these errors says of its closure, after what the closure does (velt_sema `MUST_STAY`).
const STAYS: &str = ", so it must stay on the task that created it";

/// As many errors of one cause as are said one by one.
const ALONE: usize = 3;
/// As many closures as one error names all, and how many of more.
const ALL: usize = 30;
const SOME: usize = 10;

/// What is said of the line that sends, by the end of the label there (velt_sema `labels::reaches`).
const CAUSES: [(&str, &str); 6] = [
    (
        "reaches `spawn` here",
        "this `spawn` may run what it is given on another thread",
    ),
    (
        "is passed here to a function that runs it on other threads",
        "this call gives a value to a function that runs it on other threads",
    ),
    (
        "reaches `shared(...)` here",
        "every thread may use what this `shared(...)` holds",
    ),
    (
        "is put in a `Mutex` here, which other threads may lock",
        "other threads may lock this `Mutex`",
    ),
    (
        "is sent on a channel here",
        "this sends a value to a task that may run on another thread",
    ),
    (
        "settles a promise here, which another task may await",
        "this settles a promise that a task on another thread may await",
    ),
];

/// The cause of `d`, one of these errors: where it is, and what is said of it.
fn cause(d: &Diagnostic) -> Option<(Span, &'static str)> {
    let at = d.labels.get(1)?;
    let said = CAUSES.iter().find(|c| at.message.ends_with(c.0))?;
    // (A closure that is sent itself is where the change belongs, with advice of its own.)
    let by_type = ["it is stored in ", "made a dynamic value"];
    if !by_type.iter().any(|t| at.message.contains(t)) {
        return None;
    }
    (d.is_error() && d.message.ends_with(STAYS)).then_some((at.span, said.1))
}

/// `diags` as they are printed: more than [`ALONE`] of one cause as one error, where the first was.
pub(super) fn grouped(diags: &[Diagnostic]) -> Vec<Cow<'_, Diagnostic>> {
    let mut of: HashMap<Span, Vec<&Diagnostic>> = HashMap::new();
    for d in diags {
        if let Some((at, _)) = cause(d) {
            of.entry(at).or_default().push(d);
        }
    }
    let mut out = vec![];
    for d in diags {
        match cause(d).map(|c| (c, &of[&c.0])) {
            Some(((at, said), all)) if all.len() > ALONE => {
                if std::ptr::eq(all[0], d) {
                    out.push(Cow::Owned(as_one(at, said, all)));
                }
            }
            _ => out.push(Cow::Borrowed(d)),
        }
    }
    out
}

fn as_one(at: Span, said: &str, all: &[&Diagnostic]) -> Diagnostic {
    let text = format!(
        "{said}, and by its type the value may hold {} closures that must stay on the task that created them",
        all.len()
    );
    let mut one = Diagnostic::error(text, at);
    let shown = if all.len() > ALL { SOME } else { all.len() };
    for d in &all[..shown] {
        let does = d.message.strip_suffix(STAYS).unwrap_or(&d.message);
        let holder = (d.labels[1].message.split_once("stored in "))
            .and_then(|(_, rest)| Some(&rest[..=rest.rfind('`')?]))
            .and_then(|held| held.split_once("`, ").map_or(Some(held), |h| Some(h.0)))
            // (A function's own type says nothing more.)
            .filter(|held| !held.contains("=>"))
            .map(|held| match held.ends_with('`') {
                true => format!(" (stored in {held})"),
                false => format!(" (stored in {held}`)"),
            });
        one = one.with_label(
            d.labels[0].span,
            format!("{does}{}", holder.unwrap_or_default()),
        );
    }
    // Where they become values that may be of any type, each place once.
    let mut made = vec![];
    for l in all.iter().flat_map(|d| d.labels.iter().skip(2)) {
        if made.len() < ALONE && !made.contains(&l.span) {
            made.push(l.span);
            one = one.with_label(l.span, l.message.clone());
        }
    }
    if shown < all.len() {
        one = one.with_note(format!("{} more are not shown", all.len() - shown));
    }
    one = one.with_note(
        "where none of them is ever sent, give the value sent here a type that can't hold them: they can stay as they are then",
    );
    for n in &all[0].notes {
        one = one.with_note(n.clone());
    }
    one
}

#[cfg(test)]
mod tests {
    use velt_common::{Diagnostic, FileId, Span};

    use super::{grouped, CAUSES, STAYS};

    fn at(lo: u32) -> Span {
        Span {
            file: FileId(0),
            lo,
            hi: lo + 1,
        }
    }

    fn refused(lo: u32, cause: u32, holder: &str) -> Diagnostic {
        let text =
            "this closure modifies captured `n`, so it must stay on the task that created it";
        Diagnostic::error(text, at(lo)).with_label(
            at(cause),
            format!("but it is stored in {holder}, which reaches `spawn` here"),
        )
    }

    /// The causes are found by the words of the check's labels: a label worded anew would put its errors
    /// back to one each, and no other test would say so.
    #[test]
    fn every_cause_is_one_the_check_says() {
        let labels = include_str!("../../../velt_sema/src/ownership/local_async/labels.rs");
        for (label, _) in CAUSES {
            let said = format!("\"{label}\"");
            assert!(labels.contains(&said), "no label is {said} any more");
        }
        let stays = include_str!("../../../velt_sema/src/ownership/mod.rs");
        let said = format!("\"{}\"", STAYS.trim_start_matches(", "));
        assert!(stays.contains(&said), "no error ends with {said} any more");
    }

    #[test]
    fn many_errors_of_one_cause_are_one_at_the_cause() {
        let mut all: Vec<_> = (0..4).map(|i| refused(i, 90, "a `Job`")).collect();
        all.insert(2, Diagnostic::error("mismatched types", at(50)));
        all.push(refused(7, 91, "a `Job`"));
        let said = grouped(&all);
        let first = &said[0];
        assert_eq!(said.len(), 3);
        assert_eq!((first.labels[0].span, first.labels.len()), (at(90), 5));
        assert!(first.message.contains("may hold 4 closures"), "{first}");
        let what = "this closure modifies captured `n` (stored in a `Job`)";
        assert_eq!(first.labels[1].message, what);
        assert_eq!(said[1].message, "mismatched types");
        assert_eq!(said[2].labels[0].span, at(7));
    }

    #[test]
    fn closures_that_are_sent_themselves_are_said_one_by_one() {
        let text =
            "this async closure modifies captured `n`, so it must stay on the task that created it";
        let sent =
            |i| Diagnostic::error(text, at(i)).with_label(at(90), "but it reaches `spawn` here");
        assert_eq!(grouped(&(0..9).map(sent).collect::<Vec<_>>()).len(), 9);
    }

    #[test]
    fn few_are_said_one_by_one_and_very_many_counted() {
        let few: Vec<_> = (0..3).map(|i| refused(i, 90, "a `Job`")).collect();
        assert_eq!(grouped(&few).len(), 3);
        let many: Vec<_> = (0..80).map(|i| refused(i, 90, "a `Job`")).collect();
        let said = grouped(&many);
        assert_eq!((said.len(), said[0].labels.len()), (1, 11));
        assert_eq!(said[0].notes[0], "70 more are not shown");
    }
}
