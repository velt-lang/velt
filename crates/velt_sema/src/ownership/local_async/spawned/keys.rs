//! Which entry of a `Map` or a `Set` a call asks for or changes, as far as the code tells, for
//! [`super::handed_over`]: a task that asks for one (`m.get("a")`) misses nothing of a change of another
//! (`m.set("b", 2)`), nor is it said that it may where the two keys aren't known to be the same.

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, LocalId, TyKind};

use super::super::changes::in_library;
use super::flow::Flow;
use super::touched::container;
use super::unshared;

/// The key a call names.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Key {
    /// Every entry (`clear`).
    All,
    /// A literal, as text.
    Literal(String),
    /// What a local of the body has.
    Local(LocalId),
    Unknown,
}

/// What a library's method does to the `Map` or `Set` it is called on, as far as a task with a copy would see
/// it: an entry may have been there, with the same value, or not.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Entries {
    /// `set`, `add`.
    Given,
    /// `delete`, `clear`.
    Taken,
}

/// The name of the library's method `callee` of the `Map` or `Set` `args[0]`.
fn method<'c>(cx: &'c Ctx, callee: &Callee, args: &[Expr]) -> Option<&'c str> {
    let of = args.first()?.ty;
    let Callee::Def(d, _) = callee else {
        return None;
    };
    if !container(cx, of) || matches!(cx.ty.kind(of), TyKind::Array(_)) || !in_library(cx, *d) {
        return None;
    }
    match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => f.name.rsplit('.').next(),
        _ => None,
    }
}

/// The key that is the first argument of a method, after what it is called on.
pub(super) fn named(args: &[Expr]) -> Key {
    match args.get(1).map(|k| &unshared(k).kind) {
        Some(E::Lit(x)) => Key::Literal(format!("{x:?}")),
        Some(E::Local(l, _)) => Key::Local(*l),
        _ => Key::Unknown,
    }
}

/// What the call `callee(args)` does to the `Map` or `Set` `args[0]`, and to which entry.
pub(super) fn changes(cx: &Ctx, callee: &Callee, args: &[Expr]) -> Option<(Entries, Key)> {
    match method(cx, callee, args)? {
        "set" | "add" => Some((Entries::Given, named(args))),
        "delete" => Some((Entries::Taken, named(args))),
        "clear" => Some((Entries::Taken, Key::All)),
        _ => None,
    }
}

/// The one entry of the `Map` or `Set` `args[0]` that the call `callee(args)` asks for.
pub(super) fn asks(cx: &Ctx, callee: &Callee, args: &[Expr]) -> Option<Key> {
    matches!(method(cx, callee, args)?, "get" | "has").then(|| named(args))
}

impl Key {
    /// Is the entry that is changed with this key known to be the one asked for by `asked`?
    pub fn is(&self, asked: &Key) -> bool {
        match self {
            Key::All => true,
            Key::Unknown => false,
            _ => self == asked,
        }
    }

    /// The key as function `f` has it, which is made in the body `flow` is of (a closure) or is called
    /// with the `Map`.
    pub fn within(&self, cx: &Ctx, f: DefId, flow: &Flow) -> Key {
        let Key::Local(l) = self else {
            return self.clone();
        };
        let captures = match &cx.defs[f.0 as usize] {
            Some(Def::Fn(f)) if !flow.reassigned(*l) => &f.captures[..],
            _ => &[],
        };
        let own = captures.iter().find(|c| c.outer == *l);
        own.map_or(Key::Unknown, |c| Key::Local(c.inner))
    }
}
