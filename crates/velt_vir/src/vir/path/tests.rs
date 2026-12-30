use std::panic::{catch_unwind, AssertUnwindSafe};

use super::*;
use crate::vir::{AggId, Local, Place, Ty};

fn step(i: usize) -> Proj {
    match i % 4 {
        0 => Proj::Field(i as u32),
        1 => Proj::Deref(Ty::Agg(AggId(i as u32))),
        2 => Proj::Deref(Ty::Ptr),
        _ => Proj::Cast(AggId(i as u32)),
    }
}

fn list(n: usize) -> Vec<Proj> {
    (0..n).map(step).collect()
}

/// A copy is one of its own, wherever it and what it was made from go.
#[test]
fn clones_and_drops() {
    for n in [0, 1, 2, 3, 17, 200] {
        let p: ProjPath = list(n).into();
        let q = p.clone();
        drop(p);
        assert_eq!(q, list(n));
        let r = q.clone();
        drop(q);
        assert_eq!(r.into_vec(), list(n));
        let mut roomy = Vec::with_capacity(500);
        roomy.extend(list(n));
        assert_eq!(ProjPath::from(roomy), list(n));
        // Many places in a list and moved about, options, defaults.
        let mut all: Vec<Option<Place>> = (0..5)
            .map(|i| {
                (i != 2).then(|| Place {
                    local: Local(i),
                    proj: list(n).into(),
                })
            })
            .collect();
        all.rotate_left(2);
        assert!(all[0].is_none());
        let t = all[1].take();
        all.truncate(3);
        assert_eq!(t.unwrap().proj, list(n));
        let mut x: ProjPath = list(n).into();
        let old = std::mem::take(&mut x);
        assert!(x.is_empty());
        assert_eq!(old, list(n));
        x = old;
        x = x.clone();
        assert_eq!(x, list(n));
    }
}

/// From many steps to none and up again, in place and as a list.
#[test]
fn down_and_up() {
    let mut p: ProjPath = list(2).into();
    let mut v = list(2);
    for turn in 0..4 {
        while let Some(s) = p.pop() {
            assert_eq!(Some(s), v.pop());
            assert_eq!(p, v);
        }
        assert!(v.is_empty() && p.pop().is_none());
        for i in 0..turn + 2 {
            p.push(step(i));
            v.push(step(i));
            assert_eq!(p, v);
            for s in p.iter_mut() {
                *s = step(9);
            }
            for s in v.iter_mut() {
                *s = step(9);
            }
            assert_eq!(p, v);
        }
        p.extend([]);
        assert_eq!(p, v);
        p.edit(|s| s.truncate(1));
        v.truncate(1);
        assert_eq!(p, v);
        p.edit(|s| s.insert(0, step(3)));
        v.insert(0, step(3));
        assert_eq!(p, v);
        p.edit(|s| s.clear());
        v.clear();
    }
}

/// Cut at every place.
#[test]
fn split_and_part() {
    for n in 0..5 {
        for at in 0..=n {
            let (mut p, mut v): (ProjPath, _) = (list(n).into(), list(n));
            assert_eq!(p.part(at..), v[at..]);
            assert_eq!(p.part(..at), v[..at]);
            let (a, b) = (p.split_off(at), v.split_off(at));
            assert_eq!(a, b);
            assert_eq!(p, v);
            drop(p);
            assert_eq!(a, b);
        }
    }
}

/// A change that ends in a panic leaves an empty path, never half a change.
#[test]
fn a_panic_between_changes() {
    for n in [0, 1, 2, 5] {
        let mut p: ProjPath = list(n).into();
        assert!(catch_unwind(AssertUnwindSafe(|| p.edit(|s| {
            s.push(step(1));
            panic!()
        })))
        .is_err());
        assert!(p.is_empty(), "taken, not half changed");
        p.push(step(4));
        assert_eq!(p, [step(4)]);
        let mut p: ProjPath = list(n).into();
        assert!(catch_unwind(AssertUnwindSafe(|| p.split_off(n + 1))).is_err());
        p.push(step(4));
        assert_eq!(p.len(), 1);
        let mut p: ProjPath = list(n).into();
        assert!(
            catch_unwind(AssertUnwindSafe(|| p.extend((0..4).map(|i| if i == 3 {
                panic!()
            } else {
                step(i)
            }))))
            .is_err()
        );
        let _ = p.clone();
        assert!(catch_unwind(AssertUnwindSafe(|| p[9] = step(1))).is_err());
        assert!(
            catch_unwind(|| (0..4)
                .map(|i| if i == n { panic!() } else { step(i) })
                .collect::<ProjPath>())
            .is_err()
                == (n < 4)
        );
    }
}

/// Read by two threads, dropped by a third.
#[test]
fn threads() {
    let p: ProjPath = list(5).into();
    let one = ProjPath::one(step(2));
    std::thread::scope(|s| {
        for _ in 0..2 {
            s.spawn(|| {
                assert_eq!(p.clone(), list(5));
                assert_eq!(one.len(), 1)
            });
        }
    });
    std::thread::spawn(move || drop((p, one))).join().unwrap();
}

/// Two are equal when their lists are.
#[test]
fn equal_as_lists() {
    let lists: Vec<Vec<Proj>> = (0..5)
        .map(list)
        .chain([
            vec![step(1)],
            vec![step(1), step(0)],
            vec![step(0), step(1), step(3)],
        ])
        .collect();
    for a in &lists {
        for b in &lists {
            let (one, other) = (ProjPath::from(&a[..]), ProjPath::from(b.clone()));
            assert_eq!(one == other, a == b);
        }
    }
}

/// A path is the list it was made of, whatever is done to it.
#[test]
fn a_path_is_the_list_of_its_steps() {
    for n in 0..6 {
        let list: Vec<Proj> = (0..n).map(step).collect();
        let path: ProjPath = list.clone().into();
        assert_eq!((path.len(), path.is_empty()), (n, n == 0));
        assert_eq!(path, list);
        assert_eq!(path, ProjPath::from(&list[..]));
        assert_eq!(path, (0..n).map(step).collect::<ProjPath>());
        assert_eq!(format!("{path:?}"), format!("{list:?}"));
        assert_eq!(path.clone().into_vec(), list);
        assert_eq!(Some(path.clone()).as_deref(), Some(&list[..]));

        let (mut longer, mut other) = (path.clone(), list.clone());
        longer.push(step(7));
        other.push(step(7));
        assert_eq!(longer, other);
        longer.extend((0..n).map(step));
        other.extend((0..n).map(step));
        assert_eq!(longer, other);
        longer[n] = step(8);
        other[n] = step(8);
        assert_eq!(longer, other);
        assert_eq!((longer.pop(), &longer[..]), (other.pop(), &other[..]));

        for at in 0..=n {
            let (mut front, mut rest) = (path.clone(), list.clone());
            assert_eq!(front.split_off(at), rest.split_off(at));
            assert_eq!(front, rest);
        }
        // What was copied from it is as it was.
        assert_eq!(path, list);
    }
    assert_eq!(ProjPath::new().pop(), None);
}
