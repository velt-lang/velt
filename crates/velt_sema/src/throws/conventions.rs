//! The error convention of a dispatch group must be one every member can follow. In a promise
//! group (`Group::promise`) calling an entry never throws: the promises reject, which only an
//! `async` method does, so a synchronous member that can fail is an error. In any other group a
//! call throws the group's errors, so an `async` member (whose call never throws) is an error
//! when the group can fail: that happens when the interface or base method returns a type
//! parameter that an implementation instantiates with a promise.

use velt_common::{Diagnostic, Span};

use super::checks::{short_name, site_of};
use super::groups::{Group, GroupOwner};
use super::infer::member_final;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::DefId;

/// Report the members of `g` that cannot follow its error convention.
pub(super) fn check_group(cx: &mut Ctx, g: &Group) {
    let Some(owner) = &g.owner else { return };
    for &m in &g.members {
        // An overridden method is called through an entry that dispatches to the overrides
        // (`collect::forwarders`): the promise is the method's, which is in the group of its
        // class. Its result takes the errors, and so do its overrides' (`site_flow`).
        let entry = dispatched(cx, m).filter(|_| g.promise);
        let member = m;
        let m = entry.unwrap_or(m);
        let f = cx.fn_info(m);
        // Forwarders synthesized for async methods follow the convention of what they call.
        if !f.source.is_some() || f.is_async == g.promise {
            continue;
        }
        // An abstract method never runs: a call through it rejects the promise of the override
        // that runs, as through an interface method (`Group::promise`).
        if cx.abstract_methods.contains(&m) {
            continue;
        }
        let (is_getter, ret) = (f.is_getter, f.ret);
        // A finished unit's member as the app's passes raised it (`units::raised`).
        let Some(e) = cx.fn_throws(member) else {
            continue;
        };
        // What a call through a value may throw is no error of the member's: it ends the program where
        // it leaves the member. What the member certainly throws is.
        if g.promise && cx.throws_unsaid(member) {
            continue;
        }
        // With one error type a call through the entry throws what the member does (velt_vir's
        // can_throw/), and the promise it returns rejects by itself, as in JavaScript.
        if g.promise && super::common::common().types {
            continue;
        }
        // A synchronous member whose body throws nothing returns its errors in the promise it
        // returns (a `Promise<T>` written without an error type, `promise_sites`).
        let generic_ret = cx.ty.promise_payload(ret).is_none();
        if g.promise && !is_getter && !generic_ret && returns_errors(cx, m, ret, e) {
            // Its callers read one type: an `Error` allows a `TypeError`, but a promise that
            // rejects with the one is no promise that rejects with either.
            if cx.canon_error(cx.ty.promise_error(ret)) != cx.canon_error(Some(e)) {
                widens_result(cx, m, ret, e);
            }
            continue;
        }
        // What only its calls through `any` throw is no error: it ends the program where it
        // leaves the member, as in a program that converts no throwing function.
        if g.promise && !is_getter && !generic_ret && throws_only_any(cx, m, ret, e) {
            continue;
        }
        // Its promise rejects with less than the group's: its `Promise<T>` takes the rest, and the
        // program is checked again with it.
        if g.promise && !is_getter && !generic_ret && widens_result(cx, m, ret, e) {
            continue;
        }
        let diag = match g.promise {
            true if is_getter => getter_cannot_reject(cx, m, e, owner),
            true if generic_ret => generic_cannot_reject(cx, m, e, owner),
            true => must_be_async(cx, m, e, owner),
            false => cannot_be_async(cx, m, e, owner),
        };
        let diag = match failing_member(cx, g, m) {
            Some((at, label)) => diag.with_label(at, label),
            None => diag,
        };
        cx.error(diag);
    }
}

/// `C.m` and `m` of member `d`.
fn names(cx: &Ctx, d: DefId) -> (String, String, Span) {
    let f = cx.fn_info(d);
    let name = short_name(&f.name);
    let method = name.rsplit('.').next().unwrap_or(&name).to_string();
    (name, method, f.name_span)
}

/// A synchronous member of a promise group that can fail.
fn must_be_async(cx: &mut Ctx, d: DefId, e: crate::hir::TyId, owner: &GroupOwner) -> Diagnostic {
    let (name, method, at) = names(cx, d);
    let en = cx.display(e);
    let (why, how) = if owner.interface {
        (
            "it implements an interface method whose promise rejects with".to_string(),
            "a method returning a promise from an interface reports its errors through the promise, which only an `async` method does",
        )
    } else if owner.name == name {
        (
            "it and its overrides return a promise that rejects with".to_string(),
            "an overridden method returning a promise reports its errors through the promise, which only an `async` method does",
        )
    } else {
        (
            format!("`{}` and its overrides return a promise that rejects with", owner.name),
            "an overridden method returning a promise reports its errors through the promise, which only an `async` method does",
        )
    };
    Diagnostic::error(format!("`{name}` must be `async`: {why} `{en}`"), at)
        .with_note(how)
        .with_note(format!("mark it `async {method}(...)`"))
}

/// A getter of a promise group that can fail: getters cannot be `async`.
fn getter_cannot_reject(
    cx: &mut Ctx,
    d: DefId,
    e: crate::hir::TyId,
    owner: &GroupOwner,
) -> Diagnostic {
    let (name, method, at) = names(cx, d);
    let en = cx.display(e);
    Diagnostic::error(
        format!(
            "getter `{name}` cannot fail with `{en}`: `{}` returns a promise, which reports errors by rejecting, and a getter cannot be `async`",
            owner.name
        ),
        at,
    )
    .with_note(format!(
        "catch the error inside the getter, or declare `{method}` as an `async` method"
    ))
}

/// A member of a promise group returning a type parameter (a promise for this group): it
/// cannot be `async`, so it cannot fail.
fn generic_cannot_reject(
    cx: &mut Ctx,
    d: DefId,
    e: crate::hir::TyId,
    owner: &GroupOwner,
) -> Diagnostic {
    let (name, _, at) = names(cx, d);
    let en = cx.display(e);
    Diagnostic::error(
        format!(
            "`{name}` cannot fail with `{en}`: `{}` reports errors by rejecting its promise, and `{name}` returns a type parameter, so it cannot be `async`",
            owner.name
        ),
        at,
    )
    .with_note("catch the error inside it, or implement the method in a class whose return type is a promise")
}

/// An `async` member of a group that throws (its interface or base method does not return a
/// promise).
fn cannot_be_async(cx: &mut Ctx, d: DefId, e: crate::hir::TyId, owner: &GroupOwner) -> Diagnostic {
    let (name, method, at) = names(cx, d);
    let en = cx.display(e);
    let returns = match cx.mentions_params(owner.ret) {
        true => "a type parameter".to_string(),
        false => format!("`{}`", cx.display(owner.ret)),
    };
    Diagnostic::error(
        format!(
            "`{name}` cannot be `async`: calls through `{}`, which returns {returns}, throw `{en}` instead of rejecting a promise",
            owner.name
        ),
        at,
    )
    .with_note(format!(
        "`{}` does not return a promise for every type argument, so all its {} share one entry that throws",
        owner.name,
        if owner.interface { "implementations" } else { "overrides" }
    ))
    .with_note(format!(
        "make `{method}` synchronous (it may still return a promise), or catch the error inside it"
    ))
}

/// Where another member of `g` (or `d` itself) introduces an error, for a label.
fn failing_member(cx: &mut Ctx, g: &Group, d: DefId) -> Option<(Span, String)> {
    let others = g.members.iter().filter(|&&m| m != d);
    for &m in std::iter::once(&d).chain(others) {
        if !cx.fn_info(m).source.is_some() {
            continue;
        }
        let Some(e) = member_final(cx, m) else {
            continue;
        };
        let first = cx.error_members(e).first().copied()?;
        let at = site_of(cx, m, first);
        let (name, _, _) = names(cx, m);
        let en = cx.display(first);
        return Some((at, format!("`{name}` fails with `{en}` here")));
    }
    None
}

/// The method that synthesized entry `m`, no async method, calls, also through another entry (one
/// that converts the result of the one that dispatches).
fn dispatched(cx: &Ctx, m: DefId) -> Option<DefId> {
    let mut found = None;
    let mut m = m;
    loop {
        let f = cx.fn_info(m);
        if f.source.is_some() || f.is_async {
            return found;
        }
        match f.throw_srcs.as_slice() {
            [ThrowSrc::Call(d, ..)] => m = *d,
            _ => return found,
        }
        found = Some(m);
    }
}

/// Does synchronous member `d`, whose result `ret` rejects with all of the group's errors `e`,
/// throw nothing but the `any` its calls through `any` add (`Ctx::any_call_report`)?
fn throws_only_any(cx: &mut Ctx, d: DefId, ret: crate::hir::TyId, e: crate::hir::TyId) -> bool {
    let (Some(rejects), Some(any)) = (cx.ty.promise_error(ret), cx.any_error()) else {
        return false;
    };
    let at = cx.fn_info(d).name_span;
    let own = super::infer::own_final(cx, d);
    own == Some(any)
        && cx.error_outside(Some(rejects), Some(e)).is_none()
        && cx.any_call_report(at, any, None)
}

/// Does synchronous member `d`, whose result is `ret`, report the group's errors `e` through
/// the promise it returns: its body throws nothing, and its result (a `Promise<T>` written
/// without an error type, `promise_sites`) rejects with all of them.
fn returns_errors(cx: &mut Ctx, d: DefId, ret: crate::hir::TyId, e: crate::hir::TyId) -> bool {
    let Some(rejects) = cx.ty.promise_error(ret) else {
        return false;
    };
    super::infer::own_final(cx, d).is_none() && cx.error_outside(Some(rejects), Some(e)).is_none()
}

/// Synchronous member `d`, whose body throws nothing and whose result `ret` is a `Promise<T>`
/// written without an error type: adds the group's errors `e` to that site
/// (`promise_sites`). False when there is none, or the program is not checked again.
fn widens_result(cx: &mut Ctx, d: DefId, ret: crate::hir::TyId, e: crate::hir::TyId) -> bool {
    if super::infer::own_final(cx, d).is_some() {
        return false;
    }
    let site = cx.fn_info(d).ret_span.and_then(|s| cx.site_in(s, ret));
    site.is_some_and(|s| cx.seed_site_with(s, e))
}
