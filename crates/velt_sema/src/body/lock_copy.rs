//! A value copied for another task that holds a lock not behind a `shared` (#4855): the copy
//! would hold a second lock with its own value, so what one task changes under it the other
//! never sees. As the conversion to `any` (`dynamic.rs`, "it holds a lock"), it is refused, and
//! the note points to `shared<Mutex<T>>`, which every copy shares. `crate::weak_threads` finds
//! the crossings, also those a type parameter, an interface or a base class hides.

use velt_common::{Diagnostic, Span};

use crate::body::expr::iface_notes::article;
use crate::body::GenCopy;
use crate::hir::TyId;

/// Is a value crossing as `what` copied for another task? A spawned call's argument, a channel
/// message, what a closure passed to another task captures, and a spawned task's result or
/// error. Not a `shared(...)` value or a lock's own value, which tasks share, nor what every
/// async closure captures (only one that runs as a task on another thread copies it, and such
/// a call is a spawned call).
pub(crate) fn copies_for_task(what: &GenCopy) -> bool {
    matches!(
        what,
        GenCopy::Task
            | GenCopy::TaskPromise
            | GenCopy::TaskFn(_)
            | GenCopy::TaskResult
            | GenCopy::TaskError
    )
}

/// The error for a value of type `t`, holding a lock not behind a `shared`, copied for another
/// task as `what` ([`copies_for_task`]) at `span`.
pub(crate) fn lock_copy_error(
    cx: &mut crate::ctx::Ctx,
    t: TyId,
    what: &GenCopy,
    span: Span,
) -> Diagnostic {
    let tn = cx.display(t);
    let a = article(&tn);
    let msg = match what {
        GenCopy::TaskFn(name) => format!(
            "a function that uses `{name}` cannot be passed to another task: `{name}` holds a lock"
        ),
        GenCopy::TaskResult => {
            format!("{a} `{tn}` cannot be the result of a spawned task: it holds a lock")
        }
        GenCopy::TaskError => {
            format!("{a} `{tn}` cannot be thrown from a spawned task: it holds a lock")
        }
        _ => format!("{a} `{tn}` cannot be passed to another task: it holds a lock"),
    };
    Diagnostic::error(msg, span).with_note(NOTE)
}

const NOTE: &str = "a value passed to another task (a spawned call's argument, a channel message, a task's result) is copied for it, and a copied `Mutex` or `RwLock` is a second lock with its own value: share the lock instead (`shared(new Mutex(...))`, a `shared<Mutex<T>>`), which every copy shares";

/// The error for a closure passed to another task at `span` that captures the function value
/// `name` (`known`: a closure the value is, else one it may be), which uses `lock` (captured at
/// `used`), which holds a lock not behind a `shared` (#4915).
pub(crate) fn captured_fn_lock_copy_error(
    (name, known): (&str, bool),
    lock: &str,
    used: Span,
    span: Span,
) -> Diagnostic {
    let how = match known {
        true => "uses",
        false => "may be a function that uses",
    };
    Diagnostic::error(
        format!("a function that uses `{name}` cannot be passed to another task: `{name}` {how} `{lock}`, which holds a lock"),
        span,
    )
    .with_label(used, format!("`{lock}` is used here"))
    .with_note(NOTE)
}

/// The error for a function value of type `t` passed to another task at `span`, which may be a
/// closure using `name` (captured at `used`), which holds a lock not behind a `shared`.
pub(crate) fn fn_lock_copy_error(
    cx: &mut crate::ctx::Ctx,
    t: TyId,
    name: &str,
    used: Span,
    span: Span,
) -> Diagnostic {
    let tn = cx.display(t);
    Diagnostic::error(
        format!("a `{tn}` cannot be passed to another task: it may be a function that uses `{name}`, which holds a lock"),
        span,
    )
    .with_label(used, format!("`{name}` is used here"))
    .with_note(NOTE)
}
