//! A copy whose object is then seen as another type through a view (`crate::object_views`):
//!
//! ```ts
//! const m: M = small;  // a copy, of `M`'s fields alone
//! const st: Style = m; // a view of `m`, as the program writes a `Style`
//! console.log(st);     // Node: `small`, with all its fields
//! ```
//!
//! What the program does with a `Style` reaches the object `m` is, so it tells that copy from its
//! original as what it does with an `M` would (#5788): the copy becomes a view as well.

use super::verdict::{verdict, Facts, Verdict};
use super::{related, Copy};
use crate::ctx::Ctx;
use crate::hir::TyId;
use crate::object_views::Why;
use crate::symbols::Presence;

/// The copies among `copies` that only what is done through one of the views `viewed` tells from
/// their originals, each to add to those. `may` says which can be a view, by index.
pub(super) fn through_views<'a>(
    cx: &mut Ctx,
    copies: &'a [Copy],
    viewed: &[(&'a Copy, Why<'a>)],
    may: impl Fn(&Ctx, usize) -> bool,
    facts: &Facts<'a>,
) -> Vec<(&'a Copy, Why<'a>)> {
    let mut views: Vec<usize> = (0..copies.len())
        .filter(|&i| viewed.iter().any(|v| std::ptr::eq(v.0, &copies[i])))
        .collect();
    let mut rest: Vec<usize> = (0..copies.len())
        .filter(|&i| !views.contains(&i) && may(cx, i))
        .collect();
    let mut out = vec![];
    loop {
        let found = rest.iter().enumerate().find_map(|(at, &i)| {
            let why = shown_through(cx, copies, i, &views, facts)?;
            Some((at, i, why))
        });
        let Some((at, i, why)) = found else {
            return out;
        };
        rest.remove(at);
        views.push(i);
        out.push((&copies[i], why));
    }
}

/// What tells the copy `i` from its original through the views `views` of it, and those of these.
fn shown_through<'a>(
    cx: &mut Ctx,
    copies: &[Copy],
    i: usize,
    views: &[usize],
    facts: &Facts<'a>,
) -> Option<Why<'a>> {
    let c = &copies[i];
    let mut of: Vec<usize> = vec![];
    let mut types: Vec<TyId> = vec![c.to];
    while let Some(t) = types.pop() {
        for &v in views {
            if !of.contains(&v) && related(cx, copies[v].from, t) {
                of.push(v);
                types.push(copies[v].to);
            }
        }
    }
    let adds = of.iter().any(|&v| adds_field(cx, c, copies[v].to, facts));
    let looks = Facts {
        record_writes: facts.record_writes,
        writes: if adds { &[] } else { facts.writes },
        seen: facts.seen,
        in_keys: facts.in_keys,
        looks: facts.looks,
    };
    for v in of {
        let seen_as = Copy {
            to: copies[v].to,
            ..c.clone()
        };
        // A dynamic value may come from either conversion (`CopyFlow` follows each).
        for k in [i, v] {
            match verdict(cx, (&seen_as, k), &looks, None) {
                Some(Verdict::Write(w)) => return Some(Why::Write(w)),
                Some(Verdict::Seen(t, span, how)) => return Some(Why::Seen(t, span, how)),
                _ => {}
            }
        }
    }
    None
}

/// Does the program write a field through an `as_` that the original of `c` doesn't have? A view
/// can't add it (#924), so that write would stop the program where one to the copy works: such a
/// copy only becomes a view where the program shows it otherwise.
fn adds_field(cx: &mut Ctx, c: &Copy, as_: TyId, facts: &Facts) -> bool {
    facts.writes.iter().any(|w| {
        !w.dynamic
            && cx.declared_presence(c.from, &w.name) == Some(Presence::No)
            && w.ty.is_some_and(|t| related(cx, t, as_))
    })
}
