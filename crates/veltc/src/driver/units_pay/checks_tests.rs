use super::{Checks, LIMITS};

/// The rounds of a program whole and by the unit.
type Rounds = (usize, usize);

/// Which of the checks of `programs`, one after another, go by the unit, and after which a whole
/// one had told that the rounds before were few enough.
fn checks(programs: impl IntoIterator<Item = Rounds>) -> (Vec<usize>, Vec<usize>) {
    checks_of(false, programs)
}

/// [`checks`] of a `large` program or not.
fn checks_of(large: bool, programs: impl IntoIterator<Item = Rounds>) -> (Vec<usize>, Vec<usize>) {
    let mut note = Checks::default();
    let (mut by_unit, mut told) = (vec![], vec![]);
    for (k, (whole, unit)) in programs.into_iter().enumerate() {
        let goes = note.why_whole().is_none();
        if goes {
            by_unit.push(k);
        }
        note = note.after(goes, if goes { unit } else { whole }, large);
        // Every step goes through the note's text.
        let text = note.text();
        let words: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(Checks::parse(&words), Some(note.clone()), "{text}");
        if note.told == Some(0) {
            told.push(k);
        }
    }
    (by_unit, told)
}

#[test]
fn a_program_goes_whole_when_the_unit_takes_more_than_twice_the_rounds() {
    let same = |rounds: Rounds| checks([rounds; 6]).0;
    // One or two rounds need no whole check to tell.
    for few in [(1, 1), (1, 2), (2, 1), (2, 2)] {
        assert_eq!(same(few), [0, 1, 2, 3, 4, 5], "{few:?}");
    }
    // Three and more pay one, once.
    for within in [(2, 3), (2, 4), (5, 9), (6, 6)] {
        assert_eq!(same(within), [0, 2, 3, 4, 5], "{within:?}");
        assert_eq!(checks([within; 100]).0.len(), 99, "{within:?}");
    }
    for over in [(1, 3), (1, 4), (2, 5), (4, 13)] {
        assert_eq!(same(over), [0, 4], "{over:?}");
    }
}

/// Each round of a large program costs more than the unit saves. Its first check is whole
/// (`Note::not_for_large`), which this rule alone doesn't have: the first try pays it here.
#[test]
fn a_large_program_goes_whole_when_the_unit_takes_a_round_more() {
    let same = |rounds: Rounds| checks_of(true, [rounds; 200]).0;
    for few in [(1, 1), (2, 1), (3, 3)] {
        assert_eq!(same(few).len(), 200 - usize::from(few.0 == 3), "{few:?}");
    }
    // 20 whole checks after the first try, then 40, 80 and 100.
    for more in [(1, 2), (2, 3), (1, 4)] {
        assert_eq!(same(more), [0, 21, 62, 143], "{more:?}");
    }
}

#[test]
fn a_program_of_too_many_rounds_is_tried_after_a_pause_that_grows() {
    // 3 whole checks, then 6, 12, 20 and 20 again.
    assert_eq!(checks([(1, 4); 70]).0, [0, 4, 11, 24, 45, 66]);
    // Another edit takes the rounds away: back after 3 whole checks, and the pause is 3 again.
    let edits = |over: &[usize], n: usize| {
        let rounds = |k| if over.contains(&k) { (1, 4) } else { (1, 1) };
        checks((0..n).map(rounds)).0
    };
    assert_eq!(edits(&[1], 8), [0, 1, 5, 6, 7]);
    assert_eq!(edits(&[0, 5], 12), [0, 4, 5, 9, 10, 11]);
}

/// An edit that takes the rounds over the limit and back ten times: few of the checks are whole to
/// tell their rounds, and those that are whole are the ones that wait.
#[test]
fn an_edit_that_swings_pays_one_telling_check_in_a_pause() {
    let swings = |a: Rounds, b: Rounds| {
        let (by_unit, told) = checks((0..20).map(|k| if k % 2 == 0 { a } else { b }));
        (20 - by_unit.len(), told)
    };
    // Rounds within twice those of its own whole check: one tells it, and no more is whole.
    assert_eq!(swings((2, 3), (2, 1)), (1, vec![1]));
    // The whole check after them is of the other program, and tells less: a pause of 3 and one of
    // 6, whose last check is of the program itself.
    assert_eq!(swings((1, 1), (2, 3)), (9, vec![]));
    // Rounds over the limit: pauses of 3 and 6, and again from 3, as the other takes one.
    assert_eq!(swings((1, 1), (1, 4)), (14, vec![]));
    // The rounds go up with each edit, over twice those last told: checks 1 and 14 tell, and the
    // pauses between are 3 and 6.
    let (by_unit, told) = checks((0..20).map(|k| (k + 2, 2 * k + 3)));
    assert_eq!((20 - by_unit.len(), told), (14, vec![1, 14]));
}

/// Whatever the edits do.
#[test]
fn no_two_telling_checks_are_within_a_pause() {
    let mut seed = 7u64;
    let mut below = |n: u64| {
        seed = (seed.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let (mut some, mut close) = (0, 0);
    for _ in 0..2000 {
        let programs: Vec<Rounds> = (0..60)
            .map(|_| (below(6) as usize + 1, below(12) as usize + 1))
            .collect();
        let told = checks(programs).1;
        some += told.len();
        close += (told.windows(2))
            .filter(|w| w[1] - w[0] <= LIMITS.pauses.0)
            .count();
    }
    assert!(some > 1000, "{some} telling checks");
    assert_eq!(close, 0);
}

#[test]
fn a_damaged_note_is_none() {
    for text in ["", "1 2 3 3", "x 4 3 3 -", "1 - 3 3 -", "1 4 3 3 0 0"] {
        let words: Vec<&str> = text.split_whitespace().collect();
        assert_eq!(Checks::parse(&words), None, "{text}");
    }
}
