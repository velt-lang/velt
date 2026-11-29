//! The closures and objects a `read` callback's bodies made and still use, given to the
//! caller's containers (`made_copied`, `wrapped_changers`, called from `check_callback`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use super::regions::Key;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, ExprKind as E, LocalId, TyId};

/// What `wrapped_changers` needs from a callback's check (`super::crossings`).
pub(super) struct Kept {
    /// The closures stored into the caller's containers (body, closure, store).
    pub(super) stored: Vec<(DefId, DefId, Span)>,
    /// Variables of the bodies declared with a closure literal → that closure.
    pub(super) made_fns: FxHashMap<Key, DefId>,
    /// A closure's capture → the variable it captures in the function around it.
    pub(super) alias: FxHashMap<Key, Key>,
    /// The types the value the callback reads may hold.
    pub(super) lock_tys: FxHashSet<TyId>,
    /// The `read` callback.
    pub(super) callback: DefId,
}

/// Report a closure a `read` callback's bodies store into the caller's containers that reaches
/// (through its captures, and theirs) a closure the bodies made and still call afterwards
/// (captured as a share: `fs.push(() => take())`, then `take()`), when that closure puts into a
/// variable of the bodies' own (`mine`) what read mode holds uncounted: a variable of the
/// caller's whose type the lock's value can hold (`v: number[]` beside an
/// `RwLock<{ items: number[] }>`). The store keeps `mine` as it is, and the later call's
/// change would stay uncounted where the stored closure holds it (a write after free). A
/// closure that puts in only what the bodies made, or values of other types, is the same
/// closure in both places, as in JavaScript (velt_vir glue/transfer_env.rs).
pub(super) fn wrapped_changers(cx: &mut Ctx, k: &Kept, reported: &mut FxHashSet<Span>) {
    for &(body, n, at) in &k.stored {
        let mut work = vec![n];
        let mut seen = FxHashSet::default();
        while let Some(w) = work.pop() {
            if !seen.insert(w) {
                continue;
            }
            let caps: Vec<(LocalId, bool)> = match &cx.defs[w.0 as usize] {
                Some(Def::Fn(f)) => f.captures.iter().map(|c| (c.outer, c.share)).collect(),
                _ => continue,
            };
            let around = if w == n {
                body
            } else {
                parent_of(k, w).unwrap_or(body)
            };
            for (outer, share) in caps {
                let origin = resolve(k, (around, outer));
                let Some(&t) = k.made_fns.get(&origin) else {
                    continue;
                };
                work.push(t);
                let Some(changed) = share.then(|| changes_uncounted(cx, k, t)).flatten() else {
                    continue;
                };
                if !reported.insert(at) {
                    return;
                }
                let name = match &cx.defs[origin.0 .0 as usize] {
                    Some(Def::Fn(f)) => f.body.locals[origin.1 .0 as usize].name.clone(),
                    _ => return,
                };
                cx.error(
                    Diagnostic::error(
                        format!("this gives the caller's containers a closure that calls `{name}`, which the `read` callback made and still calls afterwards, and `{name}` changes `{changed}`"),
                        at,
                    )
                    .with_note(format!("what the callback's later calls of `{name}` put into `{changed}` could be the caller's or the lock's objects, which the stored closure would then hold without counting them; store the closure as the last use of `{name}` in the callback, or declare `{changed}` outside the `read`")),
                );
                work.clear();
                break;
            }
        }
    }
}

/// The function closure `w` is written in, from its captures' aliases.
fn parent_of(k: &Kept, w: DefId) -> Option<DefId> {
    k.alias
        .iter()
        .find(|((d, _), _)| *d == w)
        .map(|(_, (p, _))| *p)
}

/// The variable `key` captures, through the closures around it, where it is declared.
fn resolve(k: &Kept, mut key: Key) -> Key {
    let mut n = 0;
    while let Some(&next) = k.alias.get(&key) {
        key = next;
        n += 1;
        if n > 64 {
            break;
        }
    }
    key
}

/// The name of a variable of the bodies' own that closure `t` captures and puts a value into
/// that read mode holds uncounted (`wrapped_changers`), if any.
fn changes_uncounted(cx: &mut Ctx, k: &Kept, t: DefId) -> Option<String> {
    let callback_caps: FxHashSet<LocalId> = match &cx.defs[k.callback.0 as usize] {
        Some(Def::Fn(f)) => f.captures.iter().map(|c| c.inner).collect(),
        _ => return None,
    };
    let Some(Def::Fn(tf)) = &cx.defs[t.0 as usize] else {
        return None;
    };
    let caps: FxHashSet<LocalId> = tf.captures.iter().map(|c| c.inner).collect();
    // A capture of the caller's: through the closures around `t`, one the callback captured.
    let callers = |l: LocalId| {
        let (d, v) = resolve(k, (t, l));
        d == k.callback && callback_caps.contains(&v)
    };
    let mut found: Option<String> = None;
    crate::visit::exprs(&tf.body.block, &mut |e| {
        let E::Call { args, .. } = &e.kind else {
            return;
        };
        let Some(E::Local(m, _)) = args.first().map(|a| &a.kind) else {
            return;
        };
        if !caps.contains(m) || callers(*m) || found.is_some() {
            return;
        }
        let gives = args[1..].iter().any(|a| {
            let mut x = a;
            while let E::Call { callee: crate::hir::Callee::Intrinsic(crate::hir::Intrinsic::Share), args } = &x.kind {
                match args.as_slice() {
                    [y] => x = y,
                    _ => break,
                }
            }
            matches!(x.kind, E::Local(v, _) if caps.contains(&v) && callers(v) && k.lock_tys.contains(&x.ty))
        });
        if gives {
            found = Some(tf.body.locals[m.0 as usize].name.clone());
        }
    });
    found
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
