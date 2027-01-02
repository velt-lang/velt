//! Where every error is an `Error` (`throws::common`), a written `throws` clause says what the
//! function's own code throws: its `throw`s and those of the functions it calls by name. What a
//! call through a value throws (a parameter, an interface's method, an `any`) may be anything, says
//! no type, and isn't counted.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use super::given_fns;
use super::groups::GroupBound;
use crate::ctx::Ctx;
use crate::defs::{FnKind, ThrowSrc};
use crate::hir::{DefId, TyId, TyKind};

/// Reports each of `fns` whose body throws an error its clause leaves out.
pub(super) fn check(cx: &mut Ctx, fns: &[DefId]) {
    if !super::common::common().rules {
        return;
    }
    for &d in fns {
        let by_c = cx.fn_info(d).declared_throws.filter(|t| t.by_c);
        if let Some(clause) = by_c {
            // C takes no error: one of a call through a value ends the program there.
            if let Some((Out::Error(m), at)) = lets_out(cx, d, true) {
                report_to_c(cx, d, clause.span, m, at);
            }
            continue;
        }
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

/// Reports what function `d`, written `throws never` at `clause`, lets out: an error it throws, or a
/// call of a function whose errors nothing says, outside a `try`.
fn check_never(cx: &mut Ctx, d: DefId, clause: Span) {
    if let Some((what, at)) = lets_out(cx, d, false) {
        report_never(cx, d, clause, what, at);
    }
}

/// `d`, which C calls (an `@export` function, or one whose address `span` takes), throws `m` at `at`.
fn report_to_c(cx: &mut Ctx, d: DefId, span: Span, m: TyId, at: Span) {
    let export = cx.c_exports.iter().find(|e| e.def == d);
    let what = match export {
        Some(e) => format!("the `@export` function `{}`", e.name),
        None => {
            let name = super::checks::short_name(&cx.fn_info(d).name).to_string();
            format!("`{name}`, whose address is given to C,")
        }
    };
    let shown = cx.display(m);
    cx.error(
        Diagnostic::error(
            format!("{what} may throw `{shown}`, which can't reach C"),
            span,
        )
        .with_label(at, "thrown here")
        .with_note(crate::decorators::export::NO_EXCEPTIONS),
    );
}

fn report_never(cx: &mut Ctx, d: DefId, clause: Span, what: Out, at: Span) {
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

/// The first error that `d`, or a function it calls by name, is known to let out: not what a call
/// through a value may throw.
pub(super) fn certain(cx: &mut Ctx, d: DefId) -> Option<TyId> {
    match lets_out(cx, d, true) {
        Some((Out::Error(m), _)) => Some(m),
        _ => None,
    }
}

/// The first of what `d`, or a function it calls by name, lets out, and where in `d`; with `certain`
/// no call whose errors nothing says.
fn lets_out(cx: &mut Ctx, d: DefId, certain: bool) -> Option<(Out, Span)> {
    let never = cx.ty.never;
    let (mut seen, mut classes) = (FxHashSet::default(), FxHashSet::default());
    seen.insert(d);
    // Each with the function whose body they are of.
    let mut todo: Vec<(Vec<ThrowSrc>, Option<Span>, DefId)> = vec![(shown_srcs(cx, d), None, d)];
    while let Some((srcs, from, of)) = todo.pop() {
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
                ThrowSrc::Through(..) | ThrowSrc::Indirect(..) | ThrowSrc::AnyCall(_)
                    if certain =>
                {
                    continue
                }
                ThrowSrc::Through(..) | ThrowSrc::Indirect(..) => return Some((Out::Call, at)),
                ThrowSrc::AnyCall(_) => return Some((Out::Call, at)),
                ThrowSrc::Slot { iface, slot, .. } => {
                    let m = cx.iface(*iface).and_then(|i| i.methods.get(*slot as usize));
                    match m.and_then(|m| m.throws).and_then(|t| t.written) {
                        Some(w) => Some(w),
                        None if certain => continue,
                        None => return Some((Out::Call, at)),
                    }
                }
                ThrowSrc::Defaults(c, args, span) => {
                    if classes.insert(*c) {
                        let srcs = super::defaults_srcs(cx, *c, args, *span);
                        todo.push((srcs, Some(at), of));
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
                            let may = !std_errors(cx, *g).is_empty();
                            if !certain && may && !given_fns::awaits_value(cx, of, s.span()) {
                                // Only through a function it is given: what that throws.
                                match given_fns::given_at(cx, of, *g, s.span()) {
                                    Some(given) => todo.push((given, Some(at), of)),
                                    None => return Some((Out::Call, at)),
                                }
                            }
                            continue;
                        }
                        None => {
                            if seen.insert(*g) {
                                todo.push((shown_srcs(cx, *g), Some(at), *g));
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
                if !known && (certain || given_fns::awaits_value(cx, of, s.span())) {
                    continue;
                }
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
    if bound.decl.written == Some(cx.ty.never) {
        for &d in members {
            // One with a clause of its own is checked against that (`check`), and the clause
            // against this one.
            let own = cx.try_fn(d).map(|f| (f.module, f.declared_throws));
            let Some((module, own)) = own else {
                continue;
            };
            if cx.scopes[module].is_std || own.is_some_and(|t| t.written == Some(cx.ty.never)) {
                continue;
            }
            if let Some(m) = own.and_then(|t| t.written) {
                wider_clause(cx, d, m, bound);
                continue;
            }
            if let Some((what, at)) = lets_out(cx, d, false) {
                report_never(cx, d, bound.decl.span, what, at);
            }
        }
        return;
    }
    let mut written = bound.clone();
    written.decl.ty = bound.decl.written;
    for &d in members {
        if cx.try_fn(d).is_none_or(|f| cx.scopes[f.module].is_std) {
            continue;
        }
        let allowed = super::groups::member_bound(cx, &written, d);
        // Its own clause may not say more either, whatever the body throws.
        let own = cx.fn_info(d).declared_throws.and_then(|t| t.written);
        let own = own.filter(|&t| t != cx.ty.never);
        if let Some(m) = own.and_then(|t| cx.error_outside(allowed, Some(t))) {
            wider_clause(cx, d, m, bound);
            continue;
        }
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

/// Reports that the clause of `d` names the error `m`, which the clause `bound` of the method it
/// implements or overrides leaves out.
fn wider_clause(cx: &mut Ctx, d: DefId, m: TyId, bound: &GroupBound) {
    let f = cx.fn_info(d);
    let at = f.declared_throws.map_or(f.name_span, |t| t.span);
    let short = super::checks::short_name;
    let (name, owner) = (short(&f.name), short(&bound.owner));
    let mn = cx.display(m);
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

/// The first error that `d`, or a function it calls by name, throws and `clause` doesn't hold, and
/// where in `d`.
fn outside(cx: &mut Ctx, d: DefId, clause: Option<TyId>) -> Option<(TyId, Span)> {
    let mut seen = FxHashSet::default();
    seen.insert(d);
    let mut classes = FxHashSet::default();
    // What is still to look at, the first last, each with the place in `d` it comes from.
    let start = shown_srcs(cx, d);
    let own = own_errors(&start, cx.ty.never);
    let mut todo: Vec<(ThrowSrc, Span, bool)> = (start.into_iter().rev())
        .map(|s| {
            let (at, own) = (s.span(), own.contains(&s.span()));
            (s, at, own)
        })
        .collect();
    while let Some((s, at, own)) = todo.pop() {
        let (members, plain) = match s {
            ThrowSrc::Direct(t, _) => (cx.error_members(t), own),
            ThrowSrc::Call(g, targs, _) => {
                let Some(f) = cx.try_fn(g) else {
                    continue;
                };
                let written = f.declared_throws.and_then(|t| t.written);
                match written {
                    Some(w) => {
                        let w = cx.subst(w, &targs);
                        (cx.error_members(w), true)
                    }
                    None if cx.scopes[f.module].is_std => (std_errors(cx, g), false),
                    None => {
                        if seen.insert(g) {
                            push(&mut todo, shown_srcs(cx, g), at, cx.ty.never);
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

/// What `d` throws, without what no clause has to name: the errors of a plain field's write, where
/// some proxy of the program may refuse one, and the like (`Ctx::hidden_throws`). They reach the
/// caller's `catch` all the same.
pub(crate) fn shown_srcs(cx: &Ctx, d: DefId) -> Vec<ThrowSrc> {
    let srcs = cx.fn_info(d).throw_srcs.iter();
    srcs.filter(|s| !cx.hidden_throws.contains(&s.span()))
        .cloned()
        .collect()
}

/// The errors that function `g` of std throws, without those no clause has to name either. An operation
/// of the language on an `any` (`o.constructor`, `for (const x of o)`, `{ a, ...rest } = o`,
/// `Object.keys(o)`) is a call of a function of `std/lang` or the prelude: the `TypeError` or
/// `RangeError` of a value that is none for it is said by no type. They reach the caller's `catch` too.
/// (What a module a program imports throws, as `new URL(text)`, is an error like any other.)
fn std_errors(cx: &mut Ctx, g: DefId) -> Vec<TyId> {
    let Some(t) = cx.fn_throws(g) else {
        return vec![];
    };
    let mut members = cx.error_members(t);
    members.retain(|&m| !cx.ty.is_bottom(m));
    let name = &cx.fn_info(g).name;
    if name.starts_with("std/lang/") || name.starts_with("std/prelude/") {
        let classes = ["TypeError", "RangeError"].map(|name| cx.prelude_adt(name));
        members.retain(|&m| match cx.ty.kind(m) {
            TyKind::Adt(d, _) => !classes.contains(&Some(*d)),
            _ => true,
        });
    }
    members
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
