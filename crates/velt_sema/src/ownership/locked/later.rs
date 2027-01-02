//! An outside object a `with` callback stores into the locked value is stored as a copy
//! (`super::stores`): the variable keeps the original. Using the variable after the `with`
//! then sees an object the value no longer holds, unlike JavaScript, so such a later use is an
//! error, like a variable used after `shared(x)` took it (super module docs).

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use super::handles::is_handle;
use super::own_copies::changes_param;
use super::regions::holds_shared;
use super::summary::{outer_mode, Summaries};
use super::values;
use crate::body::places::place_root;
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Capture, Def, DefId, Expr, ExprKind as E, LocalId, PassMode, Stmt, StmtKind as S, TyId,
    TyKind, UseMode,
};
use crate::visit::{self, VisitMut};

/// How sure it is that a variable went into the locked value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stored {
    /// By its name.
    Named,
    /// A call handed it back (`super::handed_back`): a warning.
    HandedBack,
    /// A call may have, or it may have gone into what isn't of the value: a warning.
    Perhaps,
    /// By its name, an object of plain fields, which may still be read: a warning where it is changed.
    Plain,
}

/// Is a use of a variable of type `ty` refused after a lock's callback stored it into the value, which got a copy? A
/// struct of plain fields (a handle) behaves the same as its copy, and so does one that also holds `shared` values: its
/// copy reaches the same shared objects. An object of plain fields may still be read: only a change tells the two
/// apart ([`Stored::Plain`]). (A record with named members is a brand of its record.)
pub(super) fn refuses_later_use(cx: &mut Ctx, s: &Summaries, ty: TyId) -> bool {
    let ty = cx.brand_base(ty).unwrap_or(ty);
    cx.class_of(ty).is_some()
        || matches!(cx.ty.kind(ty), TyKind::Array(_))
        || (holds_shared(cx, ty) && !is_handle(cx, s, ty, 0))
}

/// Report a variable used after the callback `c` stored it into the value as a copy, or as
/// itself (a resource without `clone()`, `later`).
pub(super) fn later_uses(
    cx: &mut Ctx,
    res: &mut values::Resolver,
    c: DefId,
    (inward, how): (Vec<(LocalId, Span, bool)>, Stored),
    reported: &mut FxHashSet<Span>,
) {
    let Some(f) = res.parent(cx, c) else { return };
    let at = cx.fn_info(c).span;
    let mut seen = FxHashSet::default();
    for (l, stored, itself) in inward {
        if !seen.insert(l) {
            continue;
        }
        let Some(use_at) = later(cx, (how == Stored::Plain).then_some(&mut *res), f, l, at) else {
            continue;
        };
        if !reported.insert(use_at) {
            continue;
        }
        let (name, ty) = match &cx.defs[f.0 as usize] {
            Some(Def::Fn(body)) => {
                let local = &body.body.locals[l.0 as usize];
                (local.name.clone(), local.ty)
            }
            _ => continue,
        };
        if itself {
            resource_used_later(cx, &name, ty, use_at, stored);
            continue;
        }
        let msg = match how {
            Stored::Perhaps => format!("`{name}` is still used after `with` may have stored it in the locked value, which got a copy"),
            Stored::Plain => format!("`{name}` is changed after `with` stored it in the locked value, which got a copy"),
            Stored::Named | Stored::HandedBack => format!("`{name}` is still used after `with` stored it in the locked value, which got a copy"),
        };
        let d = match how {
            Stored::Named => Diagnostic::error(msg, use_at),
            Stored::HandedBack | Stored::Perhaps | Stored::Plain => {
                Diagnostic::warning(msg, use_at)
            }
        };
        cx.error(
            d
            .with_label(stored, "stored here as a copy: other threads use the value, and the original stays outside")
            .with_note(format!("changes to `{name}` from here on do not reach the locked value; use it through the lock (`m.with((v) => …)`), or store `{name}.clone()` to make the copy explicit")),
        );
    }
}

/// `name` (of type `ty`, owning a resource without `clone()`) is used at `use_at` after a
/// callback stored it into the value as itself, at `stored` (#458).
fn resource_used_later(cx: &mut Ctx, name: &str, ty: TyId, use_at: Span, stored: Span) {
    let part = cx.uncopyable_part(ty).unwrap_or(ty);
    let pn = cx.display(part);
    cx.error(
        Diagnostic::error(
            format!("`{name}` is still used after `with` stored it in the locked value"),
            use_at,
        )
        .with_label(stored, format!("stored here as itself: `{pn}` owns a resource and has no `clone()`, so it cannot be copied"))
        .with_note(format!("other threads use it through the lock from here on, so using `{name}` outside it would share it without the lock; use it through the lock (`m.with((v) => …)`), or give `{pn}` a `clone()` method that duplicates the resource and store `{name}.clone()`")),
    );
}

/// A use of local `l` of function `f` after `at` (the callback storing it): later in the
/// source, or anywhere in a loop around `at` that does not declare `l` (the next iteration;
/// one declaring it has a new `l` each time).
pub(super) fn later_use(cx: &mut Ctx, f: DefId, l: LocalId, at: Span) -> Option<Span> {
    later(cx, None, f, l, at)
}

/// [`later_use`]; with `res`, only one that changes what `l` is.
fn later(
    cx: &mut Ctx,
    mut res: Option<&mut values::Resolver>,
    f: DefId,
    l: LocalId,
    at: Span,
) -> Option<Span> {
    let changes = res.is_some();
    let Some(Def::Fn(mut body)) = cx.defs[f.0 as usize].take() else {
        return None;
    };
    let mut uses = Uses {
        local: l,
        changes,
        captures: vec![],
        loops: vec![],
        uses: vec![],
        decl: None,
        calls: vec![],
        given: vec![],
    };
    // Closures capturing `l` use it where they are made.
    visit::block(&mut body.body.block, &mut uses);
    cx.defs[f.0 as usize] = Some(Def::Fn(body));
    let Uses {
        captures,
        loops,
        uses,
        decl,
        calls,
        given,
        ..
    } = uses;
    let mut all = uses;
    // A function value of which it is known that it changes what it is given.
    for (callee, i, span) in calls {
        let of = res.as_mut().and_then(|res| res.expr(cx, f, &callee));
        let changes = |n: &DefId| match &cx.defs[n.0 as usize] {
            Some(Def::Fn(g)) => changes_param(g, i),
            _ => false,
        };
        if of.is_some_and(|of| of.iter().any(changes)) {
            all.push(span);
        }
    }
    for (n, span) in captures {
        if let Some(Def::Fn(c)) = &cx.defs[n.0 as usize] {
            let used = |k: &Capture| !changes || k.mode == PassMode::BorrowMut;
            if c.captures.iter().any(|k| k.outer == l && used(k)) {
                all.push(span);
            }
        }
    }
    let inside = |s: Span, o: Span| o.lo <= s.lo && s.hi <= o.hi;
    let around: Vec<Span> = loops
        .into_iter()
        .filter(|(lp, body)| inside(at, *lp) && !decl.is_some_and(|d| inside(d, *body)))
        .map(|(lp, _)| lp)
        .collect();
    all.into_iter()
        .filter(|u| !inside(*u, at))
        // (A change of what it was given since is none of the stored object.)
        .filter(|u| !changes || !given.iter().any(|g| g.lo >= at.hi && g.hi <= u.lo))
        .filter(|u| u.lo >= at.hi || around.iter().any(|lp| inside(*u, *lp)))
        .min_by_key(|u| u.lo)
}

struct Uses {
    local: LocalId,
    changes: bool,
    /// Closures made in the body, with their spans.
    captures: Vec<(DefId, Span)>,
    /// Spans of the loops in the body, with their bodies' (a variable declared in a `for`
    /// header is one for all iterations).
    loops: Vec<(Span, Span)>,
    uses: Vec<Span>,
    /// The `let` / `const` statement declaring the local.
    decl: Option<Span>,
    /// Calls of function values with the local: the function, the place among the arguments and where.
    calls: Vec<(Expr, usize, Span)>,
    /// Where the local is given another value.
    given: Vec<Span>,
}

impl VisitMut for Uses {
    fn stmt(&mut self, s: &mut Stmt) {
        if let S::While { body, .. } | S::ForOf { body, .. } = &s.kind {
            self.loops.push((s.span, body.span));
        }
        if matches!(s.kind, S::Let { local, .. } if local == self.local) {
            self.decl = Some(s.span);
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        let root = |x: &Expr| place_root(x) == Some(self.local);
        let changed = match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                !matches!(place.kind, E::Local(..)) && root(place)
            }
            E::Call { args, .. } => {
                let mut given = args.iter();
                given.any(|a| outer_mode(a) == Some(UseMode::BorrowMut) && root(a))
            }
            _ => false,
        };
        if let (
            true,
            E::Call {
                callee: Callee::Indirect(c),
                args,
            },
        ) = (self.changes, &e.kind)
        {
            let of = args.iter().enumerate().filter(|(_, a)| root(a));
            self.calls
                .extend(of.map(|(i, _)| ((**c).clone(), i, e.span)));
        }
        if let E::Assign { place, .. } = &e.kind {
            if matches!(place.kind, E::Local(l, _) if l == self.local) {
                self.given.push(e.span);
            }
        }
        match &e.kind {
            E::Local(l, _) if *l == self.local && !self.changes => self.uses.push(e.span),
            E::Closure(n) => self.captures.push((*n, e.span)),
            _ if self.changes && changed => self.uses.push(e.span),
            _ => {}
        }
    }
}
