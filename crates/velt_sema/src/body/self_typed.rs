//! The type of a module constant that functions in its own initializer read.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::ast_walk::names_in_fn_values;
use crate::body::recheck::Mark;
use crate::body::{FnCx, Want};
use crate::ctx::{Ctx, Item};
use crate::defs::{BodyState, DefInfo};
use crate::hir::{DefId, TyId, TyKind};

/// Module constant `d` without a written type, whose initializer `e` reads it inside a function
/// value (`const Level = component<P>(() => jsx(Level, …))`): typed by a trial check of `e` in
/// which those reads are of unknown type, when that gives `e` a type without them (TypeScript
/// infers it the same way). The reads then have that type. So for one that reads it through others
/// that aren't typed yet either (`Even`, whose function calls `Odd`, whose function calls `Even`).
///
/// An error of the trial is no reason against the type, as for a function's own `const`
/// (`late_consts`): most are of the unknown type (`Level(n - 1, null)`: a `null` for what?), and the
/// check after it, which knows the type, reports the others.
pub(super) fn self_typed(fcx: &mut FnCx, d: DefId, e: &velt_syntax::ast::Expr) {
    let Some(left) = fcx.cx.global(d).map(|g| g.ty) else {
        return;
    };
    // A check that was undone left the type it gave. Of one known in part the trials make something.
    let (unknown, defs) = (fcx.cx.ty.error, fcx.cx.info.len());
    let mut t = left;
    if left != unknown && fcx.incomplete_ty(left, defs, 0) {
        t = unknown;
        set_type(fcx.cx, d, t);
    }
    if !leads_back(fcx.cx, d, e) {
        return;
    }
    if let Some(t) = fcx.written_call_type(e) {
        set_type(fcx.cx, d, t);
        return;
    }
    let kept = fcx.cx.global(d).is_some_and(|g| g.stored);
    for _ in 0..TRIALS {
        match trial(fcx, d, e) {
            Trial::Is(is) => {
                t = is;
                break;
            }
            Trial::Part(part) => {
                set_type(fcx.cx, d, part);
                fcx.cx.rec.typing_in_part.push(d);
            }
            Trial::Unknown => break,
        }
    }
    fcx.cx.rec.typing_in_part.retain(|x| *x != d);
    set_type(fcx.cx, d, t);
    if let DefInfo::Global(g) = &mut fcx.cx.info[d.0 as usize] {
        g.stored = kept;
    }
}

fn set_type(cx: &mut Ctx, d: DefId, t: TyId) {
    if let DefInfo::Global(g) = &mut cx.info[d.0 as usize] {
        g.ty = t;
    }
}

/// One finds an object's type in part, one the rest by that part, and one that type again: it is none to go
/// by where the trial made it, which is undone, but the next one of its shape finds it there.
const TRIALS: usize = 3;

enum Trial {
    Is(TyId),
    /// An object type of which the trial made something, or doesn't know all (`{ n: 1, get: () => box.n }`,
    /// whose `n` says what `get` gives).
    Part(TyId),
    Unknown,
}

/// The type of `e`, constant `d`'s initializer, with `d`'s own unknown, or known in part.
fn trial(fcx: &mut FnCx, d: DefId, e: &velt_syntax::ast::Expr) -> Trial {
    let defs = fcx.cx.info.len() as u32;
    let at = fcx.cx.typing_globals.len();
    fcx.cx.typing_globals.push(d);
    let mut t = None;
    // What it checks of other constants is kept: each in a row would check the rest of it twice.
    fcx.cx.rec.keeping_tries += 1;
    fcx.trial_undone_by(Mark::rollback_keeping_bodies, |fx| {
        let ty = fx.expr(e, None, Want::Borrow).ty;
        // Before it is undone: the methods of an object literal are the trial's definitions.
        t = Some((ty, fx.incomplete_ty(ty, defs as usize, 0)));
        ty
    });
    fcx.cx.rec.keeping_tries -= 1;
    fcx.cx.typing_globals.pop();
    let again = super::recheck::typing_done(fcx.cx, at);
    let tries = &mut fcx.cx.rec.typing_tries;
    *tries = if at == 0 {
        0
    } else {
        *tries + usize::from(again)
    };
    let Some((t, in_part)) = t.filter(|(t, _)| !fcx.cx.ty.has_error(*t)) else {
        return Trial::Unknown;
    };
    let mut made = false;
    fcx.cx.ty.visit(t, &mut |k| {
        made |= matches!(k, TyKind::Adt(x, _) | TyKind::Dyn(x, _) | TyKind::Closure(x) if x.0 >= defs);
    });
    match made || in_part {
        true => Trial::Part(t),
        false => Trial::Is(t),
    }
}

/// Asks for the type of constant (or `let`) `d` where its initializer's, `t`, holds one that isn't known and nothing says
/// so: a method of an object literal without a written result that uses the constant, met in a try that was
/// undone with what it reported, is there with that result for the next check.
pub(super) fn report_unknown(fcx: &mut FnCx, d: DefId, t: TyId) {
    if !fcx.incomplete_ty(t, fcx.cx.info.len(), 0) {
        return;
    }
    // Of a declaration the parser may have dropped (`Ctx::recovered`), nothing is said.
    if !fcx.cx.recovered.is_empty() && fcx.cx.ty.has_error(t) {
        return;
    }
    // In the trial of another: this one isn't kept, and the check after it says so.
    if !fcx.cx.typing_globals.is_empty() {
        return super::recheck::read_typing(fcx.cx, 0);
    }
    let silent = !super::recheck::reported(fcx.cx);
    if let Some(g) = fcx.cx.global(d).filter(|_| silent) {
        let error = needs_type(&g.name, if g.mutable { "let" } else { "const" }, "", g.span);
        fcx.cx.error(error);
    }
}

/// `how`: through which functions, if any.
pub(super) fn needs_type(name: &str, keyword: &str, how: &str, at: Span) -> Diagnostic {
    let what = "a closure in its initializer uses it";
    // A static field is called by its class's name too.
    let (keyword, field) = (name.rsplit_once('.')).map_or((keyword, name), |(_, f)| ("static", f));
    Diagnostic::error(
        format!("type annotation needed for `{name}`: {what}{how}"),
        at,
    )
    .with_note(format!("write its type, e.g. `{keyword} {field}: T = …`"))
}

pub(super) fn set_global_state(cx: &mut Ctx, d: DefId, s: BodyState) {
    if let DefInfo::Global(g) = &mut cx.info[d.0 as usize] {
        g.state = s;
    }
}

/// How many trials that read an unknown type around them one constant's may hold, in all: those are done again.
const TRIES: usize = 256;

/// Does constant `d`, read in the trial of another, stay of unknown type there, as those around it are? Each
/// of `n` constants that all use themselves and each other would try those left again, 2^n times.
pub(super) fn stays_unknown(cx: &mut Ctx, d: DefId) -> bool {
    if cx.rec.typing_tries < TRIES {
        return false;
    }
    let stays = cx.global(d).is_some_and(|g| {
        let init = g.src.init.filter(|_| g.src.ann.is_none());
        init.is_some_and(|e| leads_back(cx, d, e))
    });
    if stays {
        super::recheck::read_typing(cx, 0);
    }
    stays
}

/// How many constants [`leads_back`] looks into.
const LIMIT: usize = 64;

/// Does a function value in `e`, the initializer of constant `to`, read `to`, itself or through one in the
/// initializer of another constant of the module that has no type yet? Inside such a trial of another
/// constant only itself: that trial needs no type of this one, and constants that all read each other
/// would each try the rest again in every try.
fn leads_back(cx: &Ctx, to: DefId, e: &velt_syntax::ast::Expr) -> bool {
    let through = cx.typing_globals.is_empty();
    let Some(m) = cx.global(to).map(|g| g.module) else {
        return false;
    };
    let mut seen = FxHashSet::default();
    let mut work = vec![e];
    let mut found = false;
    while let Some(e) = work.pop() {
        names_in_fn_values(e, &mut |of, n| {
            let Some(d) = constant_named(cx, m, of, n).filter(|_| !found) else {
                return;
            };
            found = d == to;
            if found || !through || seen.len() == LIMIT {
                return;
            }
            let untyped = cx.global(d).filter(|g| {
                g.module == m && g.src.ann.is_none() && matches!(g.state, BodyState::Unchecked)
            });
            if let Some(init) = untyped.and_then(|g| g.src.init) {
                if seen.insert(d) {
                    work.push(init);
                }
            }
        });
        if found {
            return true;
        }
    }
    false
}

/// What `name` is in module `m`, or `of.name`: a static field of class `of`, or of the nearest of its bases that
/// has one.
fn constant_named(cx: &Ctx, m: usize, of: Option<&str>, name: &str) -> Option<DefId> {
    let item = |n: &str| match cx.scopes[m].items.get(n) {
        Some(Item::Def(d)) => Some(*d),
        _ => None,
    };
    let mut class = match of {
        None => return item(name),
        Some(of) => item(of)?,
    };
    // As deep as a static field is looked for.
    for _ in 0..64 {
        let a = cx.adt(class)?;
        if let Some(&d) = a.statics.get(name) {
            return Some(d);
        }
        class = cx.class_of(a.base?)?.0;
    }
    None
}
