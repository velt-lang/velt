use super::{Checks, Note, Rounds, MOST_ROUNDS, TRY_AGAIN};

/// The rounds that keep the next build from the unit.
fn over(note: Note) -> Option<usize> {
    let over = note.rounds().filter(|&r| r > MOST_ROUNDS);
    assert_eq!(over.is_some(), note.many_rounds(false).is_some());
    over
}

fn after(steps: &[(bool, usize)]) -> Note {
    let start = Note::default();
    (steps.iter()).fold(start, |n, &(by_unit, rounds)| n.after(by_unit, rounds))
}

#[test]
fn a_whole_check_takes_back_what_the_unit_s_said_only_of_another_program() {
    // Four rounds by the unit, three whole: whole from then on.
    assert_eq!(over(after(&[(true, 4)])), Some(4));
    assert_eq!(over(after(&[(true, 4), (false, 3)])), Some(4));
    assert_eq!(over(after(&[(true, 4), (false, 3), (false, 3)])), Some(4));
    // An edit takes the rounds away.
    assert_eq!(over(after(&[(true, 4), (false, 3), (false, 1)])), None);
    // Known from whole checks alone.
    assert_eq!(over(after(&[(false, 5)])), Some(5));
    assert_eq!(over(after(&[(false, 5), (false, 2)])), None);
    assert_eq!(over(after(&[(false, 5), (false, 2), (true, 6)])), Some(6));
}

#[test]
fn the_unit_is_tried_again_after_some_whole_checks() {
    let steps = |whole: usize| [vec![(true, 4)], vec![(false, 1); whole]].concat();
    assert_eq!(over(after(&steps(TRY_AGAIN - 1))), Some(4));
    let again = after(&steps(TRY_AGAIN));
    assert_eq!(again.rounds(), None);
    // As many again when nothing changed.
    assert_eq!(over(again.after(true, 4).after(false, 1)), Some(4));
}

/// Builds have a rule of their own: more than three rounds by the unit are too many whatever a
/// whole check takes, and the unit is tried again after 20 whole ones, each time.
#[test]
fn which_way_a_build_goes_is_not_of_the_checks_rule() {
    let by_unit = |whole: usize, unit: usize| -> Vec<usize> {
        let mut note = Note::default();
        let goes = |k: &usize| {
            let goes = note.many_rounds(false).is_none();
            note = note.after(goes, if goes { unit } else { whole });
            assert_eq!((note.std, &note.checks), (None, &Checks::default()), "{k}");
            goes
        };
        (0..50).filter(goes).collect()
    };
    for few in [(1, 1), (1, 3), (3, 3)] {
        assert_eq!(by_unit(few.0, few.1).len(), 50, "{few:?}");
    }
    for many in [(1, 4), (3, 4), (6, 6), (4, 13)] {
        assert_eq!(by_unit(many.0, many.1), [0, 21, 42], "{many:?}");
    }
}

/// What a check left of its rounds is of one compiler and one std.
#[test]
fn a_check_of_another_std_takes_no_rounds_from_the_note() {
    let note = Note {
        std: Some(8),
        checks: Checks::default().after(true, 4),
        ..Note::default()
    };
    let read = Note::parse(&note.text()).unwrap();
    assert_eq!(read, note);
    assert!(read.clone().of_std(Some(8)).many_rounds(true).is_some());
    for other in [Some(9), None] {
        assert!(read.clone().of_std(other).many_rounds(true).is_none());
    }
}

#[test]
fn a_note_reads_back_and_a_damaged_one_is_none() {
    for first in [None, Some(true), Some(false)] {
        let note = Note {
            unit: Some(12),
            whole: None,
            since: 3,
            first,
            last: first.map(|_| 2),
            ..Note::default()
        };
        assert_eq!(Note::parse(&note.text()), Some(note));
    }
    for text in [
        "",
        "4",
        "4 3",
        "4 3 0 -",
        "4 x 0 - -",
        "4 3 0 later -",
        "4 3 - - -",
        "4 3 0 - x",
        "4 3 0 - - 7 1 2 3",
    ] {
        assert_eq!(Note::parse(text), None, "{text}");
    }
}

/// A large program goes by the unit only once a whole check without errors took few rounds, which a
/// check by the unit doesn't take away; one of another std knows of none.
#[test]
fn a_large_program_asks_what_its_last_whole_check_took() {
    let after = |by_unit, before: Option<usize>, rounds, ended| {
        let rounds_of = Rounds {
            check_only: true,
            note: Note {
                std: Some(8),
                last: before,
                ..Note::default()
            },
            by_unit,
            little: false,
            guessed: true,
            large: true,
        };
        rounds_of.last_whole(rounds, ended)
    };
    let goes = |last| {
        Note {
            last,
            ..Note::default()
        }
        .not_for_large()
        .is_none()
    };
    assert!(!goes(None) && !goes(Some(MOST_ROUNDS + 1)) && goes(Some(MOST_ROUNDS)));
    assert_eq!(after(false, None, 2, true), Some(2));
    assert_eq!(after(true, Some(2), 9, true), Some(2));
    // Its errors may have ended it before its rounds.
    assert_eq!(after(false, None, 1, false), None);
    assert_eq!(after(false, Some(2), 7, false), Some(7));
    let note = Note {
        std: Some(8),
        last: Some(1),
        ..Note::default()
    };
    assert_eq!(note.clone().of_std(Some(8)).last, Some(1));
    assert_eq!(note.of_std(Some(9)).last, None);
}
