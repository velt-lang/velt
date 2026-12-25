//! The many-threads walk's questions about a type (lower/transfer.rs `reaches_fn`,
//! `walk_reenters`) are answered once per lowering pass: every walk glue of the type asks them
//! again, and answering each from scratch made debug lowering about 1% slower at 10k lines
//! (#5278). So are the trace glue's: whether a value refers to a counted object.

use rustc_hash::FxHashMap;

use crate::lower::WALK_ANSWERS;

use super::std_src::check_src;

/// Locks over a tree whose nodes point back at their parents and hold a function value, and over
/// a list: their walks ask about the same classes in several glue functions.
const LOCKS: &str = include_str!("../../../../tests/golden/lang/lock_walk_cycles.velt");

#[test]
fn each_walk_question_is_answered_once_per_pass() {
    let hir = check_src(LOCKS);
    WALK_ANSWERS.with(|w| w.borrow_mut().clear());
    let program = crate::lower(&hir);
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let answers = WALK_ANSWERS.with(|w| std::mem::take(&mut *w.borrow_mut()));
    for question in ["reaches_fn", "walk_reenters"] {
        assert!(
            answers.iter().any(|(_, q, _)| *q == question),
            "the program's walks ask `{question}`"
        );
    }
    let mut times: FxHashMap<&(usize, &str, String), usize> = FxHashMap::default();
    for a in &answers {
        *times.entry(a).or_default() += 1;
    }
    let again: Vec<_> = times.iter().filter(|(_, &n)| n > 1).collect();
    assert!(
        again.is_empty(),
        "answered more than once in a pass (pass, question, type: times): {again:?}"
    );
}

/// `n` classes with a field held as `any`, and `n` function types an `any` holds, each made by
/// a closure that captures a counted object, in a program with weak `object` keys: the trace
/// glue of every class asks about every function type.
fn any_functions(n: usize) -> String {
    let mut s = String::from(
        "const keys = new WeakMap<object, any>();\nclass Node0 { next: Node0 | null = null; }\n",
    );
    for i in 0..n {
        s += &format!(
            "interface P{i} {{ p{i}: number; }}\n\
             class Held{i} {{ value: any = null; n = {i}; }}\n\
             function fill{i}(h: Held{i}): void {{\n  const node = new Node0();\n  \
             h.value = (p: P{i}) => {{ node.next = node; return p.p{i}; }};\n  \
             keys.set(h, h.value);\n}}\nfill{i}(new Held{i}());\n"
        );
    }
    s
}

/// The questions a lowering of [`any_functions`] answers, and in how many passes.
fn refers_answers(n: usize) -> (Vec<(usize, &'static str, String)>, usize) {
    let hir = check_src(&any_functions(n));
    WALK_ANSWERS.with(|w| w.borrow_mut().clear());
    let program = crate::lower(&hir);
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let mut answers = WALK_ANSWERS.with(|w| std::mem::take(&mut *w.borrow_mut()));
    answers.retain(|(_, q, _)| q.starts_with("refers") || q.starts_with("refs"));
    let mut passes: Vec<usize> = answers.iter().map(|(p, ..)| *p).collect();
    passes.sort_unstable();
    passes.dedup();
    (answers, passes.len())
}

#[test]
fn trace_glue_asks_about_each_type_once_per_pass() {
    let (few, passes) = refers_answers(10);
    let (many, more_passes) = refers_answers(40);
    let mut times: FxHashMap<&(usize, &str, String), usize> = FxHashMap::default();
    for a in &many {
        *times.entry(a).or_default() += 1;
    }
    let again = times.values().filter(|&&n| n > 1).count();
    assert_eq!(again, 0, "types answered more than once in a pass");
    // The program asks about its function types at all: each has at least one answer.
    let asked = many.iter().filter(|(_, q, _)| *q == "refers").count();
    assert!(asked >= 40, "{asked} answers for 40 function types");
    // Four times the types: at most about four times the work.
    assert_eq!(passes, more_passes);
    let (few, many) = (few.len(), many.len());
    assert!(many <= 5 * few, "{few} types walked for 10, {many} for 40");
}

/// `n` classes that each extend a base class at a type of their own, whose objects are on a cycle
/// through the list of children: `n` instantiations of the base, each with the same classes below.
fn components(n: usize) -> String {
    let mut s = String::from(
        "class Component<P> {\n  children: Component<P>[] = [];\n  props: P;\n  \
         constructor(props: P) { this.props = props; }\n  size(): number { return 0; }\n}\n",
    );
    for i in 0..n {
        s += &format!(
            "interface P{i} {{ p{i}: number; }}\n\
             class C{i} extends Component<P{i}> {{ size(): number {{ return this.props.p{i}; }} }}\n\
             function show{i}(): void {{\n  const c: Component<P{i}> = new C{i}({{ p{i}: {i} }});\n  \
             c.children.push(c);\n  console.log(c.size());\n}}\nshow{i}();\n"
        );
    }
    s
}

#[test]
fn the_classes_below_a_generic_base_are_walked_once_for_all_its_types() {
    let edges = |n: usize| {
        let hir = check_src(&components(n));
        WALK_ANSWERS.with(|w| w.borrow_mut().clear());
        let program = crate::lower(&hir);
        if let Err(errs) = crate::verify(&program) {
            panic!("verify failed:\n{}", errs.join("\n"));
        }
        let answers = WALK_ANSWERS.with(|w| std::mem::take(&mut *w.borrow_mut()));
        [
            "edge of the references walked",
            "edge of the ownership graph",
        ]
        .map(|q| answers.iter().filter(|(_, asked, _)| *asked == q).count())
    };
    let (few, many) = (edges(10), edges(40));
    for (few, many) in few.into_iter().zip(many) {
        assert!(few >= 10, "{few} edges for 10 classes");
        // Four times the classes: at most about four times the work.
        assert!(many <= 5 * few, "{few} edges for 10 classes, {many} for 40");
    }
}
