//! Tables that copies share (`DefTable::share`).

use super::DefTable;

/// A table read from a unit: an entry a copy only read is not one it wrote, and one it read
/// first and then wrote is.
#[test]
fn a_copy_lists_a_write_of_an_entry_it_had_decoded() {
    use crate::units::codec::{Arena, Codec, Reader, Writer};
    use std::rc::Rc;
    let t: DefTable<String> = (0..6).map(|i| format!("e{i}")).collect::<Vec<_>>().into();
    let mut w = Writer::new();
    t.enc(&mut w);
    let (bytes, files) = w.finish();
    let (bytes, files) = (Rc::new(bytes.into()), Rc::new(files));
    let arena = Arena::default();
    // SAFETY: what is decoded is dropped in this function, before `arena`.
    let mut r = unsafe { Reader::over_unit(&bytes, 0, &files, &arena) };
    let mut unit: DefTable<String> = Codec::dec(&mut r);
    assert_eq!(unit[5], "e5", "decoded before the copies are made");
    unit.share();
    let mut copies = [unit.clone(), unit.clone()];
    for c in &copies {
        assert_eq!((&*c[1], &*c[2], &*c[5]), ("e1", "e2", "e5"));
        assert_eq!(c.wrote().0, [], "read, not written");
    }
    copies[0][1].push('!');
    copies[1][5].push('?');
    copies[1][3].push('+');
    assert_eq!(
        (copies[0].wrote().0, copies[1].wrote().0),
        (&[1][..], &[5, 3][..])
    );
    // Joined: each copy's written entries, and nothing else of it.
    for c in &copies {
        for &i in c.wrote().0 {
            unit[i as usize] = c[i as usize].clone();
        }
    }
    drop(copies);
    assert_eq!(unit.into_vec(), ["e0", "e1!", "e2", "e3+", "e4", "e5?"]);
}

#[test]
fn copies_share_what_none_of_them_writes() {
    let mut t: DefTable<String> = vec!["a".to_string(), "b".into(), "c".into()].into();
    t.share();
    let mut copy = t.clone();
    assert_eq!(copy[1], "b", "read from the shared part");
    assert!(std::ptr::eq(&copy[1], &t[1]), "and not copied");
    copy[1].push('1');
    copy.push("d".into());
    assert_eq!((&*copy[1], &*copy[3], &*t[1], t.len()), ("b1", "d", "b", 3));
    assert_eq!(copy.wrote(), (&[1][..], 4));
    assert_eq!(copy.iter().cloned().collect::<String>(), "ab1cd");
    assert_eq!(copy.iter_read().count(), 4);
    copy[1].push('x');
    assert_eq!(copy.wrote().0, [1], "each once");
    copy.iter_mut().for_each(|s| s.push('.'));
    assert_eq!(copy.iter().cloned().collect::<String>(), "a.b1x.c.d.");
    let mut all = copy.wrote().0.to_vec();
    all.sort_unstable();
    assert_eq!(
        all,
        [0, 1, 2, 3],
        "a write of the whole table is one of each"
    );
    t[2].push('2');
    drop(copy);
    assert_eq!(t.into_vec(), ["a", "b", "c2"]);
}

/// A table that shares what it has over what it shared: each entry is the last one written before.
#[test]
fn a_shared_table_is_shared_again() {
    let mut t: DefTable<String> = vec!["a".to_string(), "b".into(), "c".into()].into();
    t.share();
    let first = t.clone();
    t[1].push('1');
    t.push("d".into());
    t.share();
    assert_eq!((t.shared_len(), t.wrote().0), (4, &[][..]));
    let mut copy = t.clone();
    copy[1].push('2');
    copy[2].push('2');
    assert!(
        std::ptr::eq(&copy[0], &first[0]),
        "of the first, through both"
    );
    assert_eq!(copy.into_vec(), ["a", "b12", "c2", "d"]);
    assert_eq!(t.iter().cloned().collect::<String>(), "ab1cd");
    assert_eq!(first.iter().cloned().collect::<String>(), "abc");
}

/// The shared part can't be written, by a copy or by the table itself: a write is of an entry of its
/// own, and one that isn't stops the compiler.
#[test]
#[should_panic(expected = "written where copies share it")]
fn a_write_of_the_shared_part_stops() {
    let slots = super::Slots::<String>::empty(2).seal();
    // SAFETY: a `String` is what the slots are of.
    unsafe { slots.set(1, "x".into()) };
}

/// What a pass opened to write and left as it was is there once.
#[test]
fn entries_written_as_they_were_are_not_kept_again() {
    let mut t: DefTable<String> = vec!["a".to_string(), "b".into(), "c".into()].into();
    assert!(t.share_changed(&|| false, |now, was| now == was));
    assert_eq!(t.last_shared(), 3, "nothing was shared before");
    let mut after = t.clone();
    after.iter_mut().for_each(|_| ());
    after[1].push('1');
    after.push("d".into());
    let whole: Vec<String> = after.iter().cloned().collect();
    let asked = std::cell::Cell::new(0);
    let waits = || asked.replace(asked.get() + 1) == 2;
    assert!(!after.share_changed(&waits, |now, was| now == was));
    assert_eq!(asked.get(), 3, "asked at each, and stops at once");
    assert!(after.iter().eq(whole.iter()) && after.wrote().1 == 4);
    assert!(after.share_changed(&|| false, |now, was| now == was));
    assert_eq!(after.last_shared(), 2, "the changed one and the new one");
    assert!(std::ptr::eq(&after[0], &t[0]) && std::ptr::eq(&after[2], &t[2]));
    let mut copy = after.clone();
    copy[0].push('0');
    assert_eq!(copy.into_vec(), ["a0", "b1", "c", "d"]);
    assert_eq!(after.iter().cloned().collect::<String>(), "ab1cd");
}
