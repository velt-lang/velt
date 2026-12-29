use std::rc::Rc;

use super::super::Slots;
use super::{per_chunk, Packed};

/// A value that counts how many of it there are.
type Counted = (Rc<()>, usize);

fn there(all: &Rc<()>) -> usize {
    Rc::strong_count(all) - 1
}

/// More slots than a chunk has room for, a third of them filled, a third with the common value.
fn filled(all: &Rc<()>, n: usize) -> Slots<Counted> {
    let mut s = Slots::empty(n);
    for i in 0..n {
        // SAFETY: an owned value is valid for the slots' type.
        unsafe {
            match i % 3 {
                0 => s.set(i, (all.clone(), i)),
                1 => s.put_common(i, || (all.clone(), usize::MAX)),
                _ => {}
            }
        }
    }
    s
}

#[test]
fn each_value_is_dropped_once_and_the_common_one_is_there_once() {
    let all = Rc::new(());
    let n = 3 * 4 * per_chunk::<Counted>();
    let mut s = filled(&all, n);
    assert_eq!(there(&all), n / 3 + 1);
    let t = s.clone();
    assert_eq!(there(&all), 2 * (n / 3 + 1));
    drop(t);
    assert_eq!(there(&all), n / 3 + 1);
    // A slot's own value goes when the common one takes its place, once.
    for _ in 0..2 {
        // SAFETY: as above.
        unsafe { s.put_common(0, || unreachable!()) };
        assert_eq!(there(&all), n / 3);
    }
    // One that has it and is written has its own from then on; the others keep the common one.
    s.get_mut(1).unwrap().1 = 7;
    assert_eq!(there(&all), n / 3 + 1);
    assert_eq!((s.get(1).unwrap().1, s.get(4).unwrap().1), (7, usize::MAX));
    // SAFETY: as above.
    unsafe { s.put(4, (all.clone(), 8)) };
    assert_eq!((s.get(4).unwrap().1, s.get(7).unwrap().1), (8, usize::MAX));
    drop(s);
    assert_eq!(there(&all), 0);
}

#[test]
fn the_values_come_out_in_the_slots_order() {
    let all = Rc::new(());
    let n = 3 * per_chunk::<Counted>();
    let mut s = filled(&all, n);
    // From the last to the first: where a value is says nothing of its slot.
    for i in (0..n).rev().filter(|i| i % 3 == 2) {
        // SAFETY: an owned value is valid for the slots' type.
        unsafe { s.set(i, (all.clone(), i)) };
    }
    s.push((all.clone(), n));
    let want = |i: usize| if i % 3 == 1 { usize::MAX } else { i };
    assert!((0..=n).all(|i| s.get(i).unwrap().1 == want(i)));
    // Written whole, each has its own.
    let mut t = s.clone();
    t.all_mut().iter_mut().for_each(|x| x.1 = 0);
    assert_eq!(there(&all), 2 * (n + 1) - (n / 3 - 1));
    drop(t);
    let v = s.into_vec();
    assert!(v.len() == n + 1 && v.iter().enumerate().all(|(i, x)| x.1 == want(i)));
    drop(v);
    assert_eq!(there(&all), 0);
}

/// What a program keeps of a table: the values there are, and where each slot's is.
#[test]
fn the_values_of_their_own_come_out_without_the_common_one() {
    const NONE: u32 = u32::MAX;
    let all = Rc::new(());
    let n = 3 * per_chunk::<Counted>();
    let mut s = filled(&all, n);
    for i in (0..n).filter(|i| i % 3 == 2) {
        // SAFETY: an owned value is valid for the slots' type.
        unsafe { s.set(i, (all.clone(), i)) };
    }
    // Written in place: each of its own once, with its number, and never the common one.
    let mut seen = vec![];
    for (i, x) in s.own_mut() {
        assert_eq!(x.1, i);
        x.1 += 1;
        seen.push(i);
    }
    let own: Vec<usize> = (0..n).filter(|i| i % 3 != 1).collect();
    assert_eq!(seen, own);
    assert_eq!(s.get(1).unwrap().1, usize::MAX);
    assert_eq!(there(&all), own.len() + 1);
    let (values, at) = s.into_own(NONE);
    // The common one is gone, no other.
    assert_eq!(there(&all), own.len());
    assert!(values.iter().map(|x| x.1).eq(own.iter().map(|i| i + 1)));
    let at = at.unwrap();
    assert_eq!(at.len(), n);
    let read = |i: usize| (at[i] != NONE).then(|| values[at[i] as usize].1);
    assert!((0..n).all(|i| read(i) == (i % 3 != 1).then_some(i + 1)));
    drop(values);
    assert_eq!(there(&all), 0);
    // A table built in memory has no common value: every slot is one of its own.
    let mut t = Slots::empty(0);
    (0..5).for_each(|i| t.push((all.clone(), i)));
    t.own_mut().for_each(|(i, x)| x.1 += i);
    let (values, at) = t.into_own(NONE);
    assert!(at.is_none() && values.iter().map(|x| x.1).eq([0, 2, 4, 6, 8]));
    drop(values);
    assert_eq!(there(&all), 0);
}

#[test]
fn a_table_with_an_empty_slot_loses_nothing_when_it_is_taken() {
    let all = Rc::new(());
    let s = filled(&all, 9);
    let taken = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.into_own(0)));
    assert!(taken.is_err());
    assert_eq!(there(&all), 0, "each value is dropped once");
    let mut s = filled(&all, 9);
    let write = || s.own_mut().for_each(|(_, x)| x.1 = 0);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(write)).is_err());
    drop(s);
    assert_eq!(there(&all), 0);
}

/// A table's decoder fills slots while what it gave out before is still read.
#[test]
fn a_value_stays_where_it_is_while_others_are_filled() {
    let n = 5 * per_chunk::<String>();
    let s = Slots::<String>::empty(n);
    // SAFETY: an owned `String` is valid for the slots' type.
    unsafe { s.set(3, "first".into()) };
    let first = s.get(3).unwrap();
    for i in (0..n).filter(|i| *i != 3) {
        // SAFETY: as above.
        unsafe { s.set(i, i.to_string()) };
        assert_eq!(first, "first");
    }
    assert!(std::ptr::eq(first, s.get(3).unwrap()));
}

#[test]
#[should_panic(expected = "entries not decoded")]
fn a_table_with_an_empty_slot_is_not_taken_whole() {
    let _ = filled(&Rc::new(()), 6).into_vec();
}

#[test]
fn the_slots_written_are_listed() {
    let all = Rc::new(());
    let mut s = filled(&all, 9);
    s.note_writes();
    // SAFETY: an owned value is valid for the slots' type.
    unsafe {
        s.set(2, (all.clone(), 2));
        s.put_common(5, || unreachable!());
        s.put(8, (all.clone(), 8));
    }
    s.get_mut(1).unwrap().1 = 1;
    assert_eq!(s.wrote(), [5, 8, 1]);
}

/// As many slots as std has definitions, of a definition's size. A program fills 2,000 of them, all over the
/// table, and gives most others the common value: what the table takes goes by those it fills. With a
/// slot of full size for each it took 6 MB, whose pages were all touched.
#[test]
fn a_table_takes_what_is_filled_not_what_there_is() {
    type Definition = [u8; 272];
    // (Miri runs this too, slowly.)
    let n = if cfg!(miri) { 2_200 } else { 22_000 };
    let mut s = Packed::<Definition>::empty(n);
    for i in 0..n {
        // SAFETY: a value without a borrow is valid for the slots' type.
        unsafe {
            match i % 11 {
                0 => s.fill(i, [1; 272]),
                _ => s.share(i, || [0; 272]),
            }
        }
    }
    let filled = n / 11 * size_of::<Definition>();
    let pointers = n * size_of::<usize>();
    assert!(
        s.bytes() <= filled + pointers + 2 * super::CHUNK_BYTES,
        "{}",
        s.bytes()
    );
    assert!(s.bytes() * 5 < n * size_of::<Definition>());
}

/// A value whose copy panics when it is told to.
struct Fails(Rc<()>, Rc<std::cell::Cell<bool>>);

impl Clone for Fails {
    fn clone(&self) -> Self {
        assert!(!self.1.get(), "told to");
        Fails(self.0.clone(), self.1.clone())
    }
}

/// A panic while a value is made leaves the slots as they were, and each value is still dropped once.
#[test]
fn a_panic_while_a_value_is_made_changes_no_slot() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let (all, fails) = (Rc::new(()), Rc::new(std::cell::Cell::new(false)));
    let make = || Fails(all.clone(), fails.clone());
    let mut s = Slots::<Fails>::empty(4);
    // SAFETY: an owned value is valid for the slots' type.
    let mut share = |i: usize, fail: bool| {
        catch_unwind(AssertUnwindSafe(|| unsafe {
            s.put_common(i, || match fail {
                true => panic!("told to"),
                false => make(),
            })
        }))
    };
    assert!(share(1, true).is_err());
    assert!(share(1, false).is_ok() && share(2, false).is_ok());
    assert!(s.get(0).is_none() && s.get(1).is_some());
    // SAFETY: as above.
    unsafe { s.set(0, make()) };
    fails.set(true);
    assert!(catch_unwind(AssertUnwindSafe(|| s.get_mut(1).is_some())).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| s.clone().len())).is_err());
    assert_eq!(there(&all), 2);
    fails.set(false);
    assert!(s.get_mut(1).is_some() && s.get_mut(1).is_some());
    assert_eq!(there(&all), 3);
    // Taken whole up to one whose copy panics: those taken and those left are dropped.
    // SAFETY: as above.
    unsafe { s.set(3, make()) };
    fails.set(true);
    assert!(catch_unwind(AssertUnwindSafe(|| s.into_vec().len())).is_err());
    assert_eq!(there(&all), 0);
}

/// A table that a panic is caught of is one to go on with: as it was, or without slots where its values were
/// being taken out.
#[test]
fn a_table_is_used_again_after_a_panic() {
    use std::panic::{catch_unwind, AssertUnwindSafe};
    let (all, fails) = (Rc::new(()), Rc::new(std::cell::Cell::new(false)));
    let make = || Fails(all.clone(), fails.clone());
    let table = |missing: Option<usize>| {
        let mut s = Slots::<Fails>::empty(5);
        for i in (0..5).filter(|i| Some(*i) != missing) {
            // SAFETY: an owned value is valid for the slots' type.
            unsafe {
                match i % 2 {
                    0 => s.set(i, make()),
                    _ => s.put_common(i, make),
                }
            }
        }
        s.note_writes();
        s
    };
    let whole = |s: &mut Slots<Fails>| {
        let len = catch_unwind(AssertUnwindSafe(|| s.all_mut().len()));
        len.ok()
    };
    // An entry is missing: nothing was taken.
    let mut s = table(Some(4));
    let before = there(&all);
    assert_eq!(whole(&mut s), None);
    assert_eq!((there(&all), s.len()), (before, 5));
    assert!(s.get(0).is_some() && s.get(4).is_none() && s.get_mut(1).is_some());
    // SAFETY: as above.
    unsafe { s.set(4, make()) };
    assert_eq!(whole(&mut s), Some(5));
    assert_eq!(there(&all), 5);
    // Written whole, its slots are one after another, and still all there after a copy that fails.
    fails.set(true);
    assert!(catch_unwind(AssertUnwindSafe(|| s.clone().len())).is_err());
    fails.set(false);
    assert_eq!((there(&all), s.all_mut().len()), (5, 5));
    s.push(make());
    assert!(s.get_mut(5).is_some() && s.clone().into_vec().len() == 6);
    drop(s);
    assert_eq!(there(&all), 0);
    // A copy fails while the values are taken out: those are gone, each dropped once.
    let mut s = table(None);
    fails.set(true);
    assert_eq!(whole(&mut s), None);
    fails.set(false);
    assert_eq!((there(&all), s.len(), s.wrote().len()), (0, 0, 0));
    assert!(catch_unwind(AssertUnwindSafe(|| s.get_mut(0).is_some())).is_err());
    assert_eq!(whole(&mut s), Some(0));
    s.push(make());
    assert!(s.get(0).is_some() && s.get_mut(0).is_some());
    assert_eq!((whole(&mut s), there(&all)), (Some(1), 1));
    drop(s);
    // One that has the common value and fails to get its own keeps it.
    let mut s = table(None);
    fails.set(true);
    assert!(catch_unwind(AssertUnwindSafe(|| s.get_mut(3).is_some())).is_err());
    fails.set(false);
    assert!(s.get(3).is_some() && s.get_mut(3).is_some() && whole(&mut s) == Some(5));
    drop(s);
    assert_eq!(there(&all), 0);
}

#[test]
fn a_value_is_where_its_alignment_wants_it() {
    #[derive(Clone)]
    #[repr(align(128))]
    struct Wide(u8);
    let mut s = Slots::<Wide>::empty(300);
    for i in 0..300 {
        // SAFETY: a value without a borrow is valid for the slots' type.
        unsafe {
            match i % 2 {
                0 => s.set(i, Wide(i as u8)),
                _ => s.put_common(i, || Wide(9)),
            }
        }
    }
    let right = |x: &Wide| std::ptr::from_ref(x).addr().is_multiple_of(128);
    assert!((0..300).all(|i| s.get(i).is_some_and(right)));
    let v = s.into_vec();
    assert!(v.iter().all(right) && v[298].0 == 298_usize as u8 && v[299].0 == 9);
}

/// The slots of a type that borrows are those of a shorter borrow too, and need not be outlived by it.
#[test]
fn slots_are_covariant_and_drop_after_what_they_borrow() {
    fn shorter<'a>(s: &'a Slots<&'static str>, _: &'a str) -> &'a Slots<&'a str> {
        s
    }
    let s = Slots::<&'static str>::empty(2);
    // SAFETY: a `&'static str` is valid for the slots' type.
    unsafe { s.set(1, "long") };
    let own = String::from("short");
    assert_eq!(shorter(&s, &own).get(1), Some(&"long"));
}
