//! The closures and objects a `read` callback's bodies made and still use, given to the
//! caller's containers (`made_copied`, `wrapped_changers`, called from `check_callback`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, LocalId, TyId};

/// Report a closure literal a `read` callback's body stores into the caller's containers that
/// shares a closure the body made and still calls afterwards (`fs.push(() => take())`, then
/// `take()`), when that closure changes a variable of the body's own that can hold counted
/// objects (`mine: number[][]`): the store keeps `mine` as it is, and what the callback's later
/// calls put into it (the caller's or the lock's objects, borrowed uncounted in read mode)
/// would stay uncounted where the stored closure holds it. A closure that changes only values
/// holding no such object (`mine: number[]`) is the same closure in both places, as in
/// JavaScript (velt_vir glue/transfer_env.rs).
pub(super) fn wrapped_changers(
    cx: &mut Ctx,
    stored: Vec<(DefId, DefId, Span)>,
    made_fns: &FxHashMap<(DefId, LocalId), DefId>,
    reported: &mut FxHashSet<Span>,
) {
    for (body, n, at) in stored {
        let shared: Vec<LocalId> = match &cx.defs[n.0 as usize] {
            Some(Def::Fn(w)) => w
                .captures
                .iter()
                .filter(|c| c.share)
                .map(|c| c.outer)
                .collect(),
            _ => continue,
        };
        for outer in shared {
            let Some(&t) = made_fns.get(&(body, outer)) else {
                continue;
            };
            let Some(changed) = changes_own(cx, body, t) else {
                continue;
            };
            if !reported.insert(at) {
                break;
            }
            let name = match &cx.defs[body.0 as usize] {
                Some(Def::Fn(f)) => f.body.locals[outer.0 as usize].name.clone(),
                _ => break,
            };
            cx.error(
                Diagnostic::error(
                    format!("this gives the caller's containers a closure that calls `{name}`, which the `read` callback made and still calls afterwards, and `{name}` changes `{changed}`"),
                    at,
                )
                .with_note(format!("what the callback's later calls of `{name}` put into `{changed}` could be the caller's or the lock's objects, which the stored closure would then hold without counting them; store the closure as the last use of `{name}` in the callback, or declare `{changed}` outside the `read`")),
            );
            break;
        }
    }
}

/// The name of a variable of `body`'s own (not one it captured) that closure `t` captures,
/// changes and can hold counted objects (`super::regions::holds_shared`), if any.
fn changes_own(cx: &mut Ctx, body: DefId, t: DefId) -> Option<String> {
    let own_captures: FxHashSet<LocalId> = match &cx.defs[body.0 as usize] {
        Some(Def::Fn(f)) => f.captures.iter().map(|c| c.inner).collect(),
        _ => return None,
    };
    let changed: Vec<(TyId, String)> = match &cx.defs[t.0 as usize] {
        Some(Def::Fn(tf)) => (tf.captures.iter())
            .filter(|c| !own_captures.contains(&c.outer))
            .map(|c| &tf.body.locals[c.inner.0 as usize])
            .filter(|l| l.mutable)
            .map(|l| (l.ty, l.name.clone()))
            .collect(),
        _ => return None,
    };
    changed
        .into_iter()
        .find(|(ty, _)| super::regions::holds_shared(cx, *ty))
        .map(|(_, name)| name)
}

/// Report a closure a `read` callback made that it gives the caller's containers while still
/// holding it (`stores::note_made`): they get a copy of what it captures, where JavaScript
/// shares the closure.
pub(super) fn made_copied(
    cx: &mut Ctx,
    stored: Vec<(DefId, LocalId, Span)>,
    reported: &mut FxHashSet<Span>,
) {
    for (d, l, at) in stored {
        if !reported.insert(at) {
            continue;
        }
        let name = match &cx.defs[d.0 as usize] {
            Some(Def::Fn(body)) => body.body.locals[l.0 as usize].name.clone(),
            _ => continue,
        };
        cx.error(
            Diagnostic::error(
                format!("this gives the caller's containers a copy of `{name}`, which the `read` callback made and still uses, where JavaScript would share it"),
                at,
            )
            .with_note(format!("the copy would not see what the callback changes through `{name}` afterwards; store a closure as its last use in the callback (it then stays the same closure), move an object's items in the callback itself, or make it outside the `read`")),
        );
    }
}
