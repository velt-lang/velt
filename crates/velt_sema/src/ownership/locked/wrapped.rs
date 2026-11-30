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

/// The name of a variable of the bodies' own that closure `t` captures and stores into a value
/// read mode may hold uncounted (`wrapped_changers`), if any. The rule keys on where the store
/// goes, not on how it is spelled: any call given that variable or a part of it (`mine.push(…)`,
/// `mine.a.unshift(…)`, `add(mine, …)`), or an assignment to a place in it (`mine[i] = …`,
/// `mine.a = …`), directly or through a `let` of a part of it, with another value, or a part of
/// one (an array or object literal's items), of a type some lock's value can hold, of a type
/// parameter or an interface type (whose value may be one).
fn changes_uncounted(cx: &mut Ctx, k: &Kept, t: DefId) -> Option<String> {
    use crate::ownership::local_closures::walk;
    let callback_caps: FxHashSet<LocalId> = match &cx.defs[k.callback.0 as usize] {
        Some(Def::Fn(f)) => f.captures.iter().map(|c| c.inner).collect(),
        _ => return None,
    };
    let Some(Def::Fn(tf)) = &cx.defs[t.0 as usize] else {
        return None;
    };
    // The bodies' own variables `t` captures: not the caller's (one the callback captured).
    let own: FxHashSet<LocalId> = (tf.captures.iter())
        .map(|c| c.inner)
        .filter(|&l| {
            let (d, v) = resolve(k, (t, l));
            !(d == k.callback && callback_caps.contains(&v))
        })
        .collect();
    // A `let` of a part of one, as the variable it is a part of.
    struct Lets<'a> {
        roots: FxHashMap<LocalId, LocalId>,
        own: &'a FxHashSet<LocalId>,
    }
    impl walk::Visit for Lets<'_> {
        fn stmt(&mut self, st: &crate::hir::Stmt) {
            if let crate::hir::StmtKind::Let {
                local,
                init: Some(init),
            } = &st.kind
            {
                if let Some(r) = root(init, self.own, &self.roots) {
                    self.roots.insert(*local, r);
                }
            }
        }
    }
    let mut lets = Lets {
        roots: FxHashMap::default(),
        own: &own,
    };
    walk::block(&tf.body.block, &mut lets);
    let roots = lets.roots;
    // The types of the body's expressions a store of which could put in a lock's object.
    let mut tys = FxHashSet::default();
    crate::visit::exprs(&tf.body.block, &mut |e| {
        tys.insert(e.ty);
    });
    let opaque = k.lock_tys.iter().any(|&l| opaque_ty(cx, l));
    let lockable: FxHashSet<TyId> = (tys.into_iter())
        .filter(|&t| {
            k.lock_tys.contains(&t)
                || opaque_ty(cx, t)
                || opaque && !cx.is_copy(t) && !cx.is_string_value(t)
        })
        .collect();
    let Some(Def::Fn(tf)) = &cx.defs[t.0 as usize] else {
        return None;
    };
    let mut changed: Option<LocalId> = None;
    struct Stores<'a> {
        lockable: &'a FxHashSet<TyId>,
        own: &'a FxHashSet<LocalId>,
        roots: &'a FxHashMap<LocalId, LocalId>,
        changed: &'a mut Option<LocalId>,
    }
    impl Stores<'_> {
        /// Does storing `e` store a value of a lockable type: `e`, or what an array, object,
        /// tuple or `new` literal of it holds (through shares, upcasts and `Some`)?
        fn lockable(&self, e: &crate::hir::Expr) -> bool {
            use crate::hir::{Callee, Intrinsic};
            if self.lockable.contains(&e.ty) {
                return true;
            }
            match &e.kind {
                E::ArrayLit(xs) | E::Tuple(xs) => xs.iter().any(|x| self.lockable(x)),
                E::AdtLit { fields: xs, .. }
                | E::New { args: xs, .. }
                | E::Variant { args: xs, .. } => xs.iter().any(|x| self.lockable(x)),
                E::WrapSome(x) | E::Upcast(x) => self.lockable(x),
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args,
                } => args.iter().any(|x| self.lockable(x)),
                _ => false,
            }
        }
    }
    impl walk::Visit for Stores<'_> {
        fn expr(&mut self, e: &crate::hir::Expr) {
            if self.changed.is_some() {
                return;
            }
            let (dest, values): (Option<LocalId>, Vec<&crate::hir::Expr>) = match &e.kind {
                E::Call { args, .. } => {
                    let at = args
                        .iter()
                        .position(|a| root(a, self.own, self.roots).is_some());
                    match at {
                        Some(i) => (
                            root(&args[i], self.own, self.roots),
                            args.iter()
                                .enumerate()
                                .filter(|(j, _)| *j != i)
                                .map(|(_, a)| a)
                                .collect(),
                        ),
                        None => (None, vec![]),
                    }
                }
                E::Assign { place, value } => (root(place, self.own, self.roots), vec![&**value]),
                _ => (None, vec![]),
            };
            if let Some(m) = dest {
                if values.iter().any(|v| self.lockable(v)) {
                    *self.changed = Some(m);
                }
            }
        }
    }
    let mut stores = Stores {
        lockable: &lockable,
        own: &own,
        roots: &roots,
        changed: &mut changed,
    };
    walk::block(&tf.body.block, &mut stores);
    changed.map(|m| tf.body.locals[m.0 as usize].name.clone())
}

/// The variable of `own` (or a `let` of a part of one, `roots`) `e` is, or is a part of.
fn root(
    e: &crate::hir::Expr,
    own: &FxHashSet<LocalId>,
    roots: &FxHashMap<LocalId, LocalId>,
) -> Option<LocalId> {
    use crate::hir::{Callee, Intrinsic};
    let mut x = e;
    loop {
        match &x.kind {
            E::Local(l, _) if own.contains(l) => return Some(*l),
            E::Local(l, _) => return roots.get(l).copied(),
            E::Field { base, .. } | E::Index { base, .. } | E::UnwrapSome(base, _) => x = base,
            E::Upcast(y) => x = y,
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => x = &args[0],
            _ => return None,
        }
    }
}

/// May a value of `t` be of any type (a type parameter, an interface or `any`)?
fn opaque_ty(cx: &Ctx, t: TyId) -> bool {
    matches!(
        cx.ty.kind(t),
        crate::hir::TyKind::Param(_) | crate::hir::TyKind::Dyn(..)
    )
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
