//! Where every error is an `Error` (`throws::common`), a written `throws` clause says what the
//! function's own code throws: its `throw`s and those of the functions it calls by name. What a
//! call through a value throws (a parameter, an interface's method, an `any`) may be anything, says
//! no type, and isn't counted.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::groups::GroupBound;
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
        if clause.written == Some(cx.ty.never) {
            check_never(cx, d, clause.span);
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

impl Ctx<'_> {
    /// `throws never` written at `t` in a function type of module `module`, `err` being what it says:
    /// a value of any function of that shape may be stored there, so it would mean nothing.
    pub(super) fn never_in_fn_type(&mut self, t: &ast::TypeExpr, err: Option<TyId>, module: usize) {
        let user = super::common::common().rules && self.common_module(module);
        let literal = matches!(&t.kind, ast::TypeExprKind::Named { path, .. }
            if matches!(&path[..], [n] if n.name == "never"));
        if user && literal && err == Some(self.ty.never) {
            self.error(
                Diagnostic::error("a function type can't say `throws never`", t.span).with_note(
                    "any function may throw: drop `throws never` here, and call the value in a `try` where its error may not get out",
                ),
            );
        }
    }
}

/// Reports what function `d`, written `throws never` at `clause`, lets out: an error it throws, or a
/// call of a function whose errors nothing says, outside a `try`.
fn check_never(cx: &mut Ctx, d: DefId, clause: Span) {
    let Some((what, at)) = lets_out(cx, d) else {
        return;
    };
    let f = cx.fn_info(d);
    let name = match f.kind {
        FnKind::Closure => "this function".to_string(),
        _ => format!("`{}`", super::checks::short_name(&f.name)),
    };
    let d = match what {
        Out::Error(m) => Diagnostic::error(
            format!(
                "{name} throws `{}`, which its `throws` clause does not allow",
                cx.display(m)
            ),
            at,
        )
        .with_note("catch the error inside the function, or drop `throws never`"),
        Out::Call => Diagnostic::error(
            format!("{name} is written `throws never`, but what this calls may throw"),
            at,
        )
        .with_note("put the call in a `try`, or drop `throws never`"),
    };
    cx.error(d.with_label(clause, "declared here"));
}

/// What a function lets out.
enum Out {
    /// An error of this class.
    Error(TyId),
    /// What a function throws that is only known when it is called.
    Call,
}

/// The first of what `d`, or a function it calls by name, lets out, and where in `d`.
fn lets_out(cx: &mut Ctx, d: DefId) -> Option<(Out, Span)> {
    let never = cx.ty.never;
    let (mut seen, mut classes) = (FxHashSet::default(), FxHashSet::default());
    seen.insert(d);
    let mut todo: Vec<(Vec<ThrowSrc>, Option<Span>)> =
        vec![(cx.fn_info(d).throw_srcs.clone(), None)];
    while let Some((srcs, from)) = todo.pop() {
        let own = own_errors(&srcs, never);
        // A call of a function whose body is known (a `const` that holds it) is that function's.
        let named: FxHashSet<Span> = (srcs.iter())
            .filter(|s| matches!(s, ThrowSrc::Call(..)))
            .map(|s| s.span())
            .collect();
        for s in &srcs {
            let at = from.unwrap_or(s.span());
            let t = match s {
                ThrowSrc::Direct(..) | ThrowSrc::Through(..) | ThrowSrc::Indirect(..)
                    if named.contains(&s.span()) =>
                {
                    continue
                }
                ThrowSrc::Direct(t, _) => Some(*t),
                ThrowSrc::Through(t, _) if *t == never => continue,
                ThrowSrc::Through(..) | ThrowSrc::Indirect(..) => return Some((Out::Call, at)),
                ThrowSrc::AnyCall(_) => return Some((Out::Call, at)),
                ThrowSrc::Slot { iface, slot, .. } => {
                    let m = cx.iface(*iface).and_then(|i| i.methods.get(*slot as usize));
                    match m.and_then(|m| m.throws).and_then(|t| t.written) {
                        Some(w) => Some(w),
                        None => return Some((Out::Call, at)),
                    }
                }
                ThrowSrc::Defaults(c, args, span) => {
                    if classes.insert(*c) {
                        let srcs = super::defaults_srcs(cx, *c, args, *span);
                        todo.push((srcs, Some(at)));
                    }
                    continue;
                }
                ThrowSrc::Call(g, targs, _) => {
                    let Some(f) = cx.try_fn(*g) else {
                        continue;
                    };
                    match f.declared_throws.and_then(|t| t.written) {
                        Some(w) => Some(cx.subst(w, targs)),
                        None if cx.scopes[f.module].is_std => {
                            let t = cx.fn_throws(*g);
                            if t.is_some_and(|t| !cx.ty.is_bottom(t)) {
                                return Some((Out::Call, at));
                            }
                            continue;
                        }
                        None => {
                            if seen.insert(*g) {
                                todo.push((cx.fn_info(*g).throw_srcs.clone(), Some(at)));
                            }
                            continue;
                        }
                    }
                }
            };
            let members = t.map(|t| cx.error_members(t)).unwrap_or_default();
            for m in members {
                if cx.ty.is_bottom(m) {
                    continue;
                }
                let known = own.contains(&s.span()) || !cx.hides_thrown(m);
                return Some((if known { Out::Error(m) } else { Out::Call }, at));
            }
        }
    }
    None
}

/// Reports each of `members`, the implementations and overrides of a method written with the clause
/// `bound`, that itself throws an error the clause leaves out.
pub(super) fn check_members(cx: &mut Ctx, bound: &GroupBound, members: &[DefId]) {
    if !super::common::common().rules || bound.decl.written.is_none() {
        return;
    }
    let mut written = bound.clone();
    written.decl.ty = bound.decl.written;
    for &d in members {
        if cx.try_fn(d).is_none_or(|f| cx.scopes[f.module].is_std) {
            continue;
        }
        let allowed = super::groups::member_bound(cx, &written, d);
        let Some((m, at)) = allowed.and_then(|t| outside(cx, d, Some(t))) else {
            continue;
        };
        let mn = cx.display(m);
        let short = super::checks::short_name;
        let (name, owner) = (short(&cx.fn_info(d).name), short(&bound.owner));
        cx.error(
            Diagnostic::error(
                format!("`{name}` throws `{mn}`, but `{owner}` does not allow it"),
                at,
            )
            .with_label(bound.decl.span, "the allowed errors are declared here")
            .with_note(
                "implementations and overrides may throw only what the method they implement declares",
            ),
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
