//! Copies in a `Set` or `Map` that is made with values (`new Set<N>(ns)` of an `N[]` whose elements were
//! converted from a `W`): Node's keys are the objects themselves, so one given twice is one key, and two
//! copies of it are two. What a program does with the keys afterwards (`has`, `add`, a loop) is an error
//! as any look by identity is (the super module). Made with values alone the program is right as long as no
//! object is given twice, which can't be told in general: a warning.

use velt_common::{Severity, Span};

use super::{report, sees::sees, Copy, Dynamic, Seen};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

/// The type of the keys that a `new` fills in, and where it is.
type Fill = (TyId, Span);
/// Where a `new` is, and the array literal it is given, with how many elements that has.
pub(crate) type FillLiteral = (Span, Span, usize);

/// The type of the keys that `new C<targs>(values)` fills in: `C` is `Set` or `Map`, or extends one and has
/// no constructor of its own.
pub(crate) fn key(cx: &mut Ctx, class: DefId, targs: Vec<TyId>) -> Option<TyId> {
    let bases = ["Set", "Map"].map(|name| cx.prelude_adt(name));
    let of = |cx: &Ctx, c: DefId| cx.adt(c)?.ctor;
    let ctor = of(cx, class)?;
    let filler = |b: &DefId| of(cx, *b) == Some(ctor);
    let base = bases.into_iter().flatten().find(filler)?;
    let chain = crate::dispatch::class_chain(cx, class, targs);
    let args = chain.into_iter().find(|(c, _)| *c == base)?.1;
    args.first().copied()
}

/// Warns of `copies` that may be keys of one of `filled`, but for those an error names (`flagged`): once for
/// each, and once for each of `filled`. A copy in an array literal that one is made with is a key of that alone.
pub(super) fn check(
    cx: &mut Ctx,
    (copies, flagged): (&[Copy], &[bool]),
    (filled, literals): (&[Fill], &[FillLiteral]),
    (in_keys, looks): (&[String], &Dynamic),
) {
    if filled.is_empty() {
        return;
    }
    let mut said: Vec<Span> = vec![];
    for (ci, c) in copies.iter().enumerate() {
        if flagged[ci] || c.fresh || c.literal || c.record || !c.callees.is_empty() {
            continue;
        }
        let own = literals.iter().find(|l| within(c, l.1)).map(|l| l.0);
        let found = filled.iter().find(|&&(t, at)| {
            let literal = literals.iter().find(|l| l.0 == at);
            !said.contains(&at)
                && own.is_none_or(|o| o == at)
                && !literal.is_some_and(|&(_, l, n)| once(copies, c, l, n))
                && sees(cx, (c, ci), (t, at, Seen::Key), in_keys, looks)
        });
        let Some(&(t, at)) = found else { continue };
        said.push(at);
        let t = cx.display(t);
        let what = format!(
            "makes a `Set` or `Map` with such values as keys (`{t}`), compared by identity"
        );
        let why = "one object given twice is one key in Node, and two copies of it are two";
        let mut d = report::seen_text(cx, c, (what, why), at, None);
        d.severity = Severity::Warning;
        cx.diags.push(d);
    }
}

/// Is `c` in the array literal at `literal`, of `n` elements, one time at most: each copy made there is of a
/// variable of its own, and `c` is one of them, or nothing but such copies is there? (A module's constant that
/// functions use too has no [`Copy::source`]: not known.)
fn once(copies: &[Copy], c: &Copy, literal: Span, n: usize) -> bool {
    let there: Vec<&Copy> = copies.iter().filter(|x| within(x, literal)).collect();
    match within(c, literal) {
        true => {
            let of = |x: &&&Copy| x.source == c.source;
            c.source.is_some() && there.iter().filter(of).count() == 1
        }
        false => there.len() >= n,
    }
}

fn within(c: &Copy, at: Span) -> bool {
    c.span.file == at.file && at.lo <= c.span.lo && c.span.hi <= at.hi
}
