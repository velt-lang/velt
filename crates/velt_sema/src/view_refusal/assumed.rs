//! What a round of the check assumes of views, and what it found more of (`Ctx::views_changed`).

/// Those of `found` that `assumed` lacks.
pub(crate) fn more_than(assumed: &[String], found: Vec<String>) -> Vec<String> {
    found.into_iter().filter(|f| !assumed.contains(f)).collect()
}

/// `assumed` with `more` ([`more_than`]), sorted, as `Ctx::may_gain_field` looks classes up. It only
/// grows: with a class of the round before given up for this one's, a class that comes back when it
/// isn't assumed, and goes when it is, would start a round each time without end. (No program is
/// known that does so: what a round assumes of a class hardly tells which views the next one has.)
pub(crate) fn grow(assumed: &mut Vec<String>, more: Vec<String>) {
    assumed.extend(more);
    assumed.sort_unstable();
}

/// How many `names` are, and the first of them, for `VELT_SEMA_TIMINGS`.
pub(super) fn told(names: &[String]) -> String {
    let some: Vec<&str> = names.iter().take(3).map(String::as_str).collect();
    match some.is_empty() {
        true => "0".into(),
        false => format!("{} ({})", names.len(), some.join(", ")),
    }
}

/// `assumed` from the next round on.
pub(super) fn assumed_now(assumed: &mut bool) -> ViewsFound {
    match std::mem::replace(assumed, true) {
        false => ViewsFound::More,
        true => ViewsFound::Again,
    }
}

/// What a round found of views (`Ctx::views_changed`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ViewsFound {
    /// All of it was assumed: no round is needed for them.
    Assumed,
    /// More than was assumed, which the next round is.
    More,
    /// Nothing that wasn't assumed already, though the round didn't take it: the next one would
    /// find it again.
    Again,
}

#[cfg(test)]
mod tests {
    use super::{grow, more_than};

    #[test]
    fn what_views_assume_only_grows() {
        let names = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let mut assumed = vec![];
        // `B` is not found in the second round, and `C` only there.
        for (found, more, after) in [("B D", 2, "B D"), ("C D", 1, "B C D"), ("B C", 0, "B C D")] {
            let new = more_than(&assumed, names(found));
            assert_eq!(new.len(), more, "{found}");
            grow(&mut assumed, new);
            assert_eq!(assumed, names(after));
        }
    }
}
