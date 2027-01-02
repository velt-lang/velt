use super::{Checks, Note, Rounds, Used, MOST_ROUNDS, TRY_AGAIN};

/// What a check of a large program counts.
fn counted(by_unit: bool, note: Note) -> Rounds {
    Rounds {
        check_only: true,
        note,
        by_unit,
        little: false,
        not_served: false,
        many_modules: false,
        little_by_load: false,
        guessed: true,
        much: (true, false),
        large: true,
    }
}

/// The rounds that keep the next build from the unit.
fn over(note: Note) -> Option<usize> {
    let over = note.rounds().filter(|&r| r > MOST_ROUNDS);
    assert_eq!(over.is_some(), note.many_rounds(false).is_some());
    over
}

fn after(steps: &[(bool, usize)]) -> Note {
    let start = Note::default();
    (steps.iter()).fold(start, |n, &(by_unit, rounds)| {
        n.after(by_unit, rounds, None)
    })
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
    assert_eq!(
        over(again.after(true, 4, None).after(false, 1, None)),
        Some(4)
    );
}

/// Builds have a rule of their own: more than three rounds by the unit are too many whatever a
/// whole check takes, and the unit is tried again after 20 whole ones, each time.
#[test]
fn which_way_a_build_goes_is_not_of_the_checks_rule() {
    let by_unit = |whole: usize, unit: usize| -> Vec<usize> {
        let mut note = Note::default();
        let goes = |k: &usize| {
            let goes = note.many_rounds(false).is_none();
            note = note.after(goes, if goes { unit } else { whole }, None);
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
        checks: Checks::default().after(true, 4, false),
        ..Note::default()
    };
    let read = Note::parse(&note.text()).unwrap();
    assert_eq!(read, note);
    assert!(read.clone().of_std(Some(8)).many_rounds(true).is_some());
    for other in [Some(9), None] {
        assert!(read.clone().of_std(other).many_rounds(true).is_none());
    }
    // Nor what the unit was left and a whole check looked at; what a whole one counted stays.
    for (used, stays) in [
        ("u---86:118:90", false),
        ("u---86", false),
        ("w---118", true),
    ] {
        let note = Note {
            std: Some(8),
            used: Used::parse(used),
            ..Note::default()
        };
        let read = Note::parse(&note.text()).unwrap();
        assert_eq!(read.used, note.used);
        assert_eq!(read.std, note.std.filter(|_| !stays), "{used}");
        if !stays {
            assert_eq!(read.clone().of_std(Some(8)).used, note.used, "{used}");
        }
        assert_eq!(read.of_std(Some(9)).used.is_some(), stays, "{used}");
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
            used: first.and_then(|_| Used::parse("w+--1076")),
            ..Note::default()
        };
        assert_eq!(Note::parse(&note.text()), Some(note));
    }
    for text in [
        "",
        "4",
        "4 3",
        "4 3 0 -",
        "4 3 0 - -",
        "4 x 0 - - -",
        "4 3 0 later - -",
        "4 3 - - - -",
        "4 3 0 - x -",
        "4 3 0 - - x",
        "4 3 0 - - - 7 1 2 3",
        // One from before the functions of std were counted.
        "4 3 0 - - 7 1 4 3 3 -",
    ] {
        assert_eq!(Note::parse(text), None, "{text}");
    }
}

/// What is known of a large program's whole checks: the last one's rounds, if it had no errors, which a
/// check by the unit doesn't take away; before any, the single round one by the unit took. One of another
/// std knows of none.
#[test]
fn a_large_program_asks_what_its_last_whole_check_took() {
    let after = |by_unit, last: Option<usize>, rounds, ended| {
        let note = Note {
            std: Some(8),
            last,
            ..Note::default()
        };
        counted(by_unit, note).last_whole(rounds, ended)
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
    // One by the unit tells of a whole one only that it takes no fewer.
    assert_eq!(after(true, None, 1, true), Some(1));
    assert_eq!(after(true, None, 2, true), None);
    assert_eq!(after(true, None, 1, false), None);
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

/// Builds of a large program, `rounds` whole and by the unit after edits: which of them go by the unit.
fn large_builds(rounds: impl IntoIterator<Item = (usize, usize)>) -> Vec<usize> {
    let mut note = Note::default();
    let mut by_unit = vec![];
    for (k, (whole, unit)) in rounds.into_iter().enumerate() {
        let goes =
            note.many_rounds(false).is_none() && (note.untried() || note.not_for_large().is_none());
        by_unit.extend(goes.then_some(k));
        let took = if goes { unit } else { whole };
        let count = counted(goes, note.clone());
        note = Note {
            last: count.last_whole(took, true),
            ..note.after(goes, took, Some(8))
        };
        assert_eq!(Note::parse(&note.text()), Some(note.clone()));
    }
    by_unit
}

/// A build of a large program that takes a round more by the unit than whole costs more so, and one that
/// changes its way compiles all of the program's functions anew: it doesn't go to and fro.
#[test]
fn a_large_program_goes_by_the_unit_while_that_takes_no_more_rounds() {
    let same = |rounds| large_builds([rounds; 250]);
    // The first is by the unit, and so are all of one that takes a single round so.
    for few in [(1, 1), (2, 1)] {
        assert_eq!(same(few), (0..250).collect::<Vec<_>>(), "{few:?}");
    }
    // After more the next one is whole, and tells. One of as many rounds goes by the unit from then on.
    for few in [(2, 2), (3, 3)] {
        let but_the_second = (0..250).filter(|&k| k != 1);
        assert_eq!(same(few), but_the_second.collect::<Vec<_>>(), "{few:?}");
    }
    // One of more was tried once.
    for more in [(1, 2), (1, 3), (2, 3), (1, 9)] {
        assert_eq!(same(more), [0], "{more:?}");
    }
    // An edit that takes a round away from a whole check brings another program.
    let edits = (0..8).map(|k| if k < 4 { (2, 3) } else { (1, 1) });
    assert_eq!(large_builds(edits), [0, 5, 6, 7]);
    // One that gives a whole check as many as the unit took leaves nothing to lose.
    let edits = (0..8).map(|k| if k < 4 { (1, 2) } else { (2, 2) });
    assert_eq!(large_builds(edits), [0, 5, 6, 7]);
}

/// Another compiler may take fewer rounds, and what an older velt left without its name is another's: a large
/// program tries the unit once more, and doesn't take over those rounds as its own.
#[test]
fn a_large_program_is_tried_again_by_another_compiler() {
    let note = Note {
        last: Some(1),
        used: Used::parse("w+-+3006"),
        ..Note::default().after(true, 2, Some(8))
    };
    let read = Note::parse(&note.text()).unwrap();
    assert_eq!(read, note);
    let same = read.clone().of_compiler(8);
    assert!(same.not_for_large().is_some());
    let other = read.of_compiler(9);
    assert!(other.not_for_large().is_none());
    assert_eq!((other.last, other.used), (note.last, note.used));
    for old in ["2 - 0 - 1 u+-+3348:3006:3348", "4 1 1 whole 1 -"] {
        let old = Note::parse(old).unwrap().of_compiler(8);
        assert!(old.not_for_large().is_none());
        // One of over three rounds is whole for them once more, and then forgets them.
        let next = Note {
            last: Some(1),
            ..old.after(false, 1, Some(8))
        };
        assert_eq!((next.unit, next.by), (None, None));
        assert!(next.many_rounds(false).is_none() && next.not_for_large().is_none());
    }
}

/// A build of a large program takes from its checks that the unit takes more rounds, if they are of this
/// compiler; and no longer when they go by the unit again.
#[test]
fn a_build_of_a_large_program_asks_its_checks() {
    let check = |rounds: &[(bool, usize)]| {
        let start = Checks::default();
        let checks = (rounds.iter()).fold(start, |c, &(by_unit, n)| c.after(by_unit, n, true));
        let note = Note {
            std: Some(5),
            by: Some(8),
            checks,
            ..Note::default()
        };
        assert_eq!(Note::parse(&note.text()), Some(note.clone()));
        note
    };
    let build = |checks: &Note, now: u64| {
        let build = Note {
            last: Some(1),
            ..Note::default()
        };
        build.with_checks(checks, now).not_for_large()
    };
    let more = check(&[(false, 1), (true, 2)]);
    assert!(build(&more, 8).is_some());
    assert!(build(&more, 9).is_none());
    assert!(build(&check(&[(false, 1), (true, 1)]), 8).is_none());
    assert!(build(&check(&[(false, 1)]), 8).is_none());
    // What a build itself took by the unit counts for it.
    let own = Note {
        last: Some(2),
        ..Note::default().after(true, 2, Some(8))
    };
    let more = check(&[(false, 1), (true, 9)]);
    assert!(own.with_checks(&more, 8).not_for_large().is_none());
}

/// A check by the unit tells how much of std the program uses as a whole one does: an edit that takes
/// the need for it away is known the next time.
#[test]
fn either_way_tells_how_much_of_std_the_program_used() {
    let before = Note {
        used: Used::parse("w---700"),
        ..Note::default()
    };
    let used = |by_unit, looked_at, left, ended| {
        let used = counted(by_unit, before.clone()).used(looked_at, left, Some(false), ended);
        used.unwrap().text()
    };
    assert_eq!(used(false, 815, None, true), "w+--815");
    assert_eq!(used(true, 67, Some(716), true), "u+--716");
    assert_eq!(used(true, 0, None, true), "u+--0");
    // It looks at more than it leaves where its rounds start over, or most of it is generic.
    assert_eq!(used(true, 172, Some(57), true), "u+--57");
    // The unit was not there, or was given up on the way.
    assert_eq!(used(true, 815, None, true), "w+--815");
    // Errors may have ended it before it had them all.
    assert_eq!(used(false, 67, None, false), "w---700");
    // A release build can't tell whether a debug one has the executor's own modules.
    let reads = Note {
        used: Used::parse("u--+378"),
        ..Note::default()
    };
    let release = |note: Note| counted(false, note).used(815, None, None, true);
    assert_eq!(release(reads).unwrap().text(), "w+-+815");
    assert_eq!(release(Note::default()).unwrap().text(), "w+--815");
}
