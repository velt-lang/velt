use super::*;

/// Closures by a letter for the text and a digit for what they capture, after the name of one that
/// has one: `n=a1`. Those in brackets are in the one before them, whose text has theirs in it:
/// `a1 [ b1 c1 ]`.
fn row(of: &str, first: u32) -> Vec<Closure> {
    let words: Vec<&str> = of.split_whitespace().collect();
    let mut out: Vec<Closure> = vec![];
    for (at, word) in words.iter().enumerate() {
        if matches!(*word, "[" | "]") {
            continue;
        }
        let (name, c) = (word.split_once('=')).map_or((None, *word), |(n, c)| (Some(n), c));
        let mut end = at + 1;
        if words.get(end) == Some(&"[") {
            let mut open = 0;
            end += (words[end..].iter())
                .take_while(|w| {
                    open += i32::from(**w == "[") - i32::from(**w == "]");
                    open > 0
                })
                .count();
        }
        out.push(Closure {
            number: first + out.len() as u32,
            at: at as u32,
            end: end as u32,
            text: hash((&c[..1], &words[at + 1..end])),
            shape: hash(c[..1].to_lowercase()),
            captures: hash(&c[1..]),
            name: name.map(hash),
        });
    }
    out
}

fn numbered(old: &str, new: &str) -> Vec<u32> {
    let old = row(old, 0);
    let mut next = old.len() as u32;
    numbers(&old, &row(new, 0), (&mut next, &mut vec![]))
}

/// (Upper case is another text of the same shape; the digits are the captures.)
#[test]
fn a_closure_that_captures_something_else_is_new_and_says_which_it_was() {
    let (old, new) = (row("a1 b2 c1", 0), row("a1 b3 c1", 0));
    let (mut next, mut left) = (3, vec![]);
    let numbers = numbers(&old, &new, (&mut next, &mut left));
    assert_eq!(
        (numbers, next, left),
        (vec![0, 3, 2], 4, vec![(1, Some(1))])
    );
    let (mut next, mut left) = (3, vec![]);
    let numbers = super::numbers(&old, &row("a1 c1", 0), (&mut next, &mut left));
    assert_eq!((numbers, next, left), (vec![0, 2], 3, vec![(1, None)]));
}

/// All of a function's closures are numbered in one row, whichever is in which.
#[test]
fn a_closure_says_which_it_is_written_in() {
    let all = row("a1 [ b1 [ c1 ] d1 ] e1", 0);
    let within = |i| super::within(&all, i, "f");
    assert_eq!(within(2), ["f::{closure#0}", "f::{closure#1}"]);
    assert_eq!(within(3), ["f::{closure#0}"]);
    assert!(within(0).is_empty() && within(4).is_empty());
}

#[test]
fn closures_left_alone_keep_their_numbers() {
    assert_eq!(numbered("a1 b2 c1", "a1 b2 c1"), [0, 1, 2]);
    assert_eq!(numbered("a1 b2 c1", "z0 a1 b2 c1"), [3, 0, 1, 2]);
    assert_eq!(numbered("a1 b2 c1", "a1 c1"), [0, 2]);
    assert_eq!(numbered("a1 b2 c1", "a1 z2 y9 c1"), [0, 3, 4, 2]);
    assert_eq!(numbered("a1 b1", "b1 a1"), [1, 0]);
    assert_eq!(numbered("a1 b2", "z1 b2 a1"), [2, 1, 0]);
    assert_eq!(numbered("", "a1 b2"), [0, 1]);
    // Edited to be like the one after it, or before it.
    assert_eq!(numbered("b1 a1", "a1 a1"), [0, 1]);
    assert_eq!(numbered("a1 b1", "a1 a1"), [0, 1]);
}

#[test]
fn an_edited_closure_is_the_one_it_was() {
    assert_eq!(numbered("a1", "e1"), [0]);
    // It captures something else.
    assert_eq!(numbered("a1", "e2"), [1]);
    assert_eq!(numbered("a1 b1 c1", "a1 e1 c1 z1"), [0, 1, 2, 3]);
    assert_eq!(numbered("a1 b1 c1", "e1 b1 f1"), [0, 1, 2]);
    // By its name, wherever it is and whatever else changed.
    assert_eq!(numbered("t=a1", "c=n1 t=e1"), [1, 0]);
    assert_eq!(numbered("t=a1 u=b1", "u=f1 z1 t=e1"), [1, 2, 0]);
    // The one beside it is the only other one there then.
    assert_eq!(numbered("t=a1 b1", "t=e1 f1"), [0, 1]);
}

/// An edit of a closure in others is one of those as well: each is the only one where it stands.
#[test]
fn an_edited_closure_in_others_is_the_one_it_was() {
    assert_eq!(numbered("a1 [ b1 ]", "a1 [ e1 ]"), [0, 1]);
    assert_eq!(
        numbered("a1 [ b1 [ c1 d1 ] ]", "a1 [ b1 [ c1 e1 ] ]"),
        [0, 1, 2, 3]
    );
    assert_eq!(
        numbered("a1 [ b1 c1 ] d1", "a1 [ n1 b1 c1 ] d1"),
        [0, 4, 1, 2, 3]
    );
    assert_eq!(numbered("a1 [ b1 c1 ]", "a1 [ b1 ]"), [0, 1]);
    assert_eq!(
        numbered("t=a1 [ b1 ] c1 [ d1 ]", "n1 t=a1 [ e1 ] c1 [ d1 ]"),
        [4, 0, 1, 2, 3]
    );
    // Two edited in one, or two around them.
    assert_eq!(numbered("a1 [ b1 c1 ]", "a1 [ e1 f1 ]"), [0, 3, 4]);
    assert_eq!(
        numbered("a1 [ b1 ] c1 [ d1 ]", "a1 [ e1 ] c1 [ f1 ]"),
        [4, 5, 6, 7]
    );
    // One taken out of a closure and one written in another.
    assert_eq!(
        numbered("a1 [ b1 ] m1 c1 [ d1 ]", "a1 m1 c1 [ d1 e1 ]"),
        [0, 2, 3, 4, 5]
    );
}

/// Nothing says which of two an edited closure was: neither is taken for it, whatever they
/// capture.
#[test]
fn a_closure_that_may_be_another_one_is_new() {
    assert_eq!(numbered("a1", "n1 e1"), [1, 2]);
    assert_eq!(numbered("a1 b2", "a1 n7 e2"), [0, 2, 3]);
    assert_eq!(numbered("a1 b1", "e1"), [2]);
    assert_eq!(numbered("a1 b1", "c1 f1"), [2, 3]);
    assert_eq!(numbered("a1 b1", "c1 e1 f1"), [2, 3, 4]);
    // Declared as something else, or no more.
    assert_eq!(numbered("t=a1", "u=e1"), [1]);
    assert_eq!(numbered("t=a1", "e1"), [1]);
    // Two have the name.
    assert_eq!(numbered("t=a1 t=b1", "t=e1 t=f1"), [2, 3]);
    // One taken out here and one added there are two.
    assert_eq!(numbered("a1 b1", "b1 e1"), [1, 2]);
}

/// Two closures of one number get unused ones where one is edited, and share them still.
#[test]
fn closures_that_share_a_number_are_new_after_an_edit() {
    let of = |text: &str| -> Vec<Closure> {
        let numbers = [0, 0, 1];
        (row(text, 0).into_iter().zip(numbers))
            .map(|(c, number)| Closure { number, ..c })
            .collect()
    };
    let mut next = 2;
    assert_eq!(
        shared(&of("a1 b1 c1"), &of("a1 b1 c1"), &mut next),
        [0, 0, 1]
    );
    assert_eq!(
        shared(&of("a1 b1 c1"), &of("a1 z1 c1"), &mut next),
        [2, 2, 3]
    );
    assert_eq!(next, 4);
}

/// Literals alone changed, so each is the one in its place, but where one is now what another was.
#[test]
fn closures_with_other_literals_change_places() {
    let places = |old: &str, new: &str| changed_places(&row(old, 0), &row(new, 0));
    assert!(!places("a1 b1", "c1 d1"));
    assert!(!places("a1 a1", "a1 b1"));
    assert!(places("a1 b1", "b1 a1"));
    assert!(places("a1 b1", "b1 c1"));
}

/// Whether or not the check says so. (A capital is the letter with other literals.)
#[test]
fn closures_edited_in_literals_alone_are_those_in_their_places() {
    let alone = |old: &str, new: &str| literals_alone(&row(old, 0), &row(new, 0));
    assert!(alone("a1 b1", "A1 B1"));
    assert!(alone("a1 a1", "A1 a1"));
    assert!(!alone("a1 b1", "A1 c1"));
    assert!(!alone("a1 b1", "A1 B2"));
    // Each would be what the other one was.
    assert!(!alone("a1 A1", "A1 a1"));
}

#[test]
fn a_text_is_compared_without_its_literals() {
    let same = |a: &str, b: &str| {
        let (a, b) = (without_literals(a), without_literals(b));
        assert!(a.is_some() && b.is_some(), "{a:?} {b:?}");
        a == b
    };
    assert!(same("() => f(\"a\", 1)", "() => f(\"b, 2\", 20.5e3)"));
    assert!(same("f('it\\'s')", "f('')"));
    assert!(same("`a ${n + 1} b`", "`c { ${n + 2}`"));
    assert!(same("`${{ a: `x${1}` }}y`", "`${{ a: `z${2}` }}`"));
    assert!(!same("`a ${n}`", "`a ${m}`"));
    assert!(!same("f(\"a\")", "g(\"a\")"));
    assert!(!same("f(x1)", "f(x2)"));
    assert!(!same("`${a}`", "`${a}${a}`"));
    for none in [
        "a / b",
        "<p>it's</p>",
        "x.match(/'/)",
        "// it's",
        "\"a",
        "`a",
    ] {
        assert_eq!(without_literals(none), None, "{none}");
    }
}

/// Thousands of closures that all changed are told by text and name, without a table.
#[test]
fn thousands_of_edited_closures_are_numbered() {
    let all = |version: u32| -> Vec<Closure> {
        (0..5000)
            .map(|i| Closure {
                number: i,
                at: 2 * i,
                end: 2 * i + 1,
                text: hash((i, version)),
                shape: hash((i, version)),
                captures: 0,
                name: (i % 4 == 0).then(|| hash(i)),
            })
            .collect()
    };
    let mut next = 5000;
    let numbers = numbers(&all(0), &all(1), (&mut next, &mut vec![]));
    for (i, &number) in numbers.iter().enumerate() {
        assert!(if i % 4 == 0 {
            number == i as u32
        } else {
            number >= 5000
        });
    }
}

#[test]
fn a_closure_has_the_name_it_is_declared_as() {
    assert_eq!(declared("f(); const tick = "), Some("tick"));
    assert_eq!(declared("{\n  export const tick = async "), Some("tick"));
    assert_eq!(declared("let t$: () => void ="), Some("t$"));
    assert_eq!(declared("  tick = "), None);
    assert_eq!(declared("const [a, b] = "), None);
    assert_eq!(declared("const same = a == "), None);
    assert_eq!(declared("const tick = wrap("), None);
    assert_eq!(declared("on(\"x\", "), None);
}

#[test]
fn a_name_is_split_at_its_last_closure() {
    assert_eq!(
        split("f::{closure#2}::{closure#0}"),
        Some(("f::{closure#2}", 0))
    );
    assert_eq!(split("f"), None);
}

/// A build of the sources of a version that saves made has none of the functions of std that nothing calls any
/// more: that is no other version, but one with other numbers, or with a function more, is.
#[test]
fn a_fresh_build_may_lack_functions_the_running_version_kept() {
    let names = |of: &[(&str, &str, u32)]| {
        let families = of.iter().map(|&(name, closures, first)| {
            let closures = row(closures, first);
            let family = Family {
                closures,
                next: 9,
                left: vec![],
                here: true,
            };
            (name.to_string(), family)
        });
        ClosureNames(families.collect(), Default::default())
    };
    let running = names(&[("use", "a1 b1", 0), ("std/each", "c1", 0)]);
    let mut fresh = names(&[("use", "a1 b1", 0), ("std/each", "", 0)]);
    fresh.0.get_mut("std/each").unwrap().here = false;
    assert!(fresh.are_of(&running) && !fresh.has_those_of(&running));
    assert!(names(&[("use", "a1 b1", 0)]).are_of(&running));
    assert!(!names(&[("use", "a1 b1", 1)]).are_of(&running));
    assert!(!names(&[("use", "a1", 0)]).are_of(&running));
    assert!(!names(&[("use", "a1 b1", 0), ("more", "a1", 0)]).are_of(&running));
}
