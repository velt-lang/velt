//! Where every error is an `Error` (`throws::common`), a written `throws` clause says what the
//! function's own code throws: its `throw`s and those of the functions it calls by name. What a
//! call through a value throws (a parameter, an interface's method, an `any`) may be anything, says
//! no type, and isn't counted.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::{FnKind, ThrowSrc};
use crate::hir::{DefId, TyId};

/// Reports each of `fns` whose body throws an error its clause leaves out.
pub(super) fn check(cx: &mut Ctx, fns: &[DefId]) {
    if !super::common::common().rules {
        return;
    }
    for &d in fns {
        let Some(clause) = cx
            .fn_info(d)
            .declared_throws
            .filter(|t| t.written.is_some())
        else {
            continue;
        };
        if cx.scopes[cx.fn_info(d).module].is_std {
            continue;
        }
        let Some((m, at)) = outside(cx, d, clause.written) else {
            continue;
        };
        let mn = cx.display(m);
        let f = cx.fn_info(d);
        let name = match f.kind {
            FnKind::Closure => "this function".to_string(),
            _ => format!("`{}`", super::checks::short_name(&f.name)),
        };
        let note = crate::body::using::clause_note(cx, m, &mn);
        cx.error(
            Diagnostic::error(
                format!("{name} throws `{mn}`, which its `throws` clause does not allow"),
                at,
            )
            .with_label(clause.span, "declared here")
            .with_note(note),
        );
    }
}

/// The first error that `d`, or a function it calls by name, throws and `clause` doesn't hold, and
/// where in `d`.
fn outside(cx: &mut Ctx, d: DefId, clause: Option<TyId>) -> Option<(TyId, Span)> {
    let mut seen = FxHashSet::default();
    seen.insert(d);
    let mut classes = FxHashSet::default();
    // What is still to look at, the first last, each with the place in `d` it comes from.
    let start = cx.fn_info(d).throw_srcs.clone();
    let own = own_errors(&start, cx.ty.never);
    let mut todo: Vec<(ThrowSrc, Span, bool)> = (start.into_iter().rev())
        .map(|s| {
            let (at, own) = (s.span(), own.contains(&s.span()));
            (s, at, own)
        })
        .collect();
    while let Some((s, at, own)) = todo.pop() {
        let (t, plain) = match s {
            ThrowSrc::Direct(t, _) => (Some(t), own),
            ThrowSrc::Call(g, targs, _) => {
                let Some(f) = cx.try_fn(g) else {
                    continue;
                };
                let written = f.declared_throws.and_then(|t| t.written);
                match written {
                    Some(w) => (Some(cx.subst(w, &targs)), true),
                    None if cx.scopes[f.module].is_std => (cx.fn_throws(g), false),
                    None => {
                        if seen.insert(g) {
                            push(&mut todo, cx.fn_info(g).throw_srcs.clone(), at, cx.ty.never);
                        }
                        continue;
                    }
                }
            }
            ThrowSrc::Defaults(c, args, span) => {
                if classes.insert(c) {
                    let srcs = super::defaults_srcs(cx, c, &args, span);
                    push(&mut todo, srcs, at, cx.ty.never);
                }
                continue;
            }
            ThrowSrc::Slot { .. }
            | ThrowSrc::Indirect(..)
            | ThrowSrc::AnyCall(_)
            | ThrowSrc::Through(..) => continue,
        };
        let members = t.map(|t| cx.error_members(t)).unwrap_or_default();
        for m in members {
            let unnamed =
                !plain && cx.hides_thrown(m) || cx.dynamic(m).is_some() || cx.mentions_params(m);
            if !unnamed && cx.error_outside(clause, Some(m)).is_some() {
                return Some((m, at));
            }
        }
    }
    None
}

fn push(todo: &mut Vec<(ThrowSrc, Span, bool)>, srcs: Vec<ThrowSrc>, at: Span, never: TyId) {
    let own = own_errors(&srcs, never);
    let more = srcs.into_iter().rev().map(|s| {
        let own = own.contains(&s.span());
        (s, at, own)
    });
    todo.extend(more);
}

/// The places where a `throw` makes the `Error` it throws ([`mark`]).
fn own_errors(srcs: &[ThrowSrc], never: TyId) -> FxHashSet<Span> {
    let marks = srcs.iter().filter_map(|s| match s {
        ThrowSrc::Through(t, at) if *t == never => Some(*at),
        _ => None,
    });
    marks.collect()
}

/// Marks the `throw new Error(...)` at `span`: its `Error` is that class, not one that says nothing
/// of what was thrown.
pub(crate) fn mark(never: TyId, span: Span) -> ThrowSrc {
    ThrowSrc::Through(never, span)
}
