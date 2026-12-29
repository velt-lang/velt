//! Which way the `velt check`s of a program go for the rounds they take (`super`): whole while one
//! by the unit takes more than [`Limits::times`] the rounds of a whole one. The rounds by the unit alone
//! don't tell, so a check that takes 3 or more, where no whole one of the program is noted, is
//! followed by a whole one that tells its. That program pays one whole check, once.
//!
//! A program that goes whole is tried by the unit after a pause, as its whole checks don't tell when
//! an edit takes the rounds away. The pause is [`Limits::pauses`]`.0` checks and doubles, up to
//! [`Limits::pauses`]`.1`, with each try that takes too many rounds again.

/// What a program's checks are held to.
pub(super) struct Limits {
    /// How many times the rounds of a whole check one by the unit may take.
    times: usize,
    /// The first pause, and the longest.
    pub(super) pauses: (usize, usize),
}

/// Measured on programs that load over 320 modules of std, in instructions, with the build cache
/// warmed. Rounds whole and by the unit, and what the unit costs against whole: 2 and 4, 27 to 37 %
/// less; 1 and 4, 12 % more; 2 and 5, 170 % more. Of 276 programs 3 or 4 take over twice as many.
pub(super) const LIMITS: Limits = Limits {
    times: 2,
    pauses: (3, 20),
};

/// Of a large program (`super::LARGE_PROGRAM`), whose rounds cost more than the unit saves, and which is
/// tried seldom: a try costs a third more than a whole check.
pub(super) const LARGE: Limits = Limits {
    times: 1,
    pauses: (20, 100),
};

/// What the checks of a program leave for its next one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Checks {
    /// The rounds of the last whole check.
    whole: Option<usize>,
    /// The rounds of the last check by the unit that took too many.
    unit: usize,
    /// How many whole checks followed that one, or are to; 0 when the last took few enough.
    pause: usize,
    /// How many of them are still to come.
    wait: usize,
    /// How many checks there were since a whole one that only told its rounds, up to the longest
    /// pause. `None`: there was no such check.
    told: Option<usize>,
}

impl Checks {
    /// Why the next check goes whole, if it does.
    pub(super) fn why_whole(&self) -> Option<String> {
        let unit = self.unit;
        (self.wait > 0).then(|| match self.whole {
            Some(whole) => {
                format!("its last check took {unit} rounds, too many against the {whole} of a whole one")
            }
            None => format!("its last check took {unit} rounds, and none is known of a whole one"),
        })
    }

    /// The rounds by the unit that keep the next check from it, where a whole one is known to take fewer.
    pub(super) fn too_many(&self) -> Option<usize> {
        (self.wait > 0 && self.whole.is_some_and(|w| self.unit > w)).then_some(self.unit)
    }

    /// Does this tell the next check something?
    pub(super) fn tells(&self) -> bool {
        *self != Checks::default()
    }

    /// After a check that took `rounds`, `by_unit` or whole, of a `large` program or not.
    pub(super) fn after(&self, by_unit: bool, rounds: usize, large: bool) -> Checks {
        let Limits { times, pauses } = if large { LARGE } else { LIMITS };
        let mut next = self.clone();
        next.told = self.told.map(|n| (n + 1).min(pauses.1));
        if by_unit {
            let few = rounds <= times * self.whole.unwrap_or(1);
            next.unit = if few { 0 } else { rounds };
            next.pause = match (few, self.pause) {
                (true, _) => 0,
                (false, 0) => pauses.0,
                (false, p) => (2 * p).min(pauses.1),
            };
            next.wait = next.pause;
            return next;
        }
        next.whole = Some(rounds);
        next.wait = self.wait.saturating_sub(1);
        // The first whole check after one of too many rounds tells whether they were. Not twice
        // within a pause, for an edit that takes the rounds up and down: the program waits then.
        let first = self.wait > 0 && self.wait == self.pause;
        if first && self.told.is_none_or(|n| n >= self.pause) && self.unit <= times * rounds {
            (next.unit, next.pause, next.wait) = (0, 0, 0);
            next.told = Some(0);
        }
        next
    }

    /// As a note has it.
    pub(super) fn text(&self) -> String {
        let number = |n: Option<usize>| n.map_or("-".to_string(), |n| n.to_string());
        let (whole, told) = (number(self.whole), number(self.told));
        format!("{whole} {} {} {} {told}", self.unit, self.pause, self.wait)
    }

    pub(super) fn parse(words: &[&str]) -> Option<Checks> {
        let [whole, unit, pause, wait, told] = *words else {
            return None;
        };
        let number = |t: &str| match t {
            "-" => Some(None),
            t => t.parse().ok().map(Some),
        };
        Some(Checks {
            whole: number(whole)?,
            unit: unit.parse().ok()?,
            pause: pause.parse().ok()?,
            wait: wait.parse().ok()?,
            told: number(told)?,
        })
    }
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
