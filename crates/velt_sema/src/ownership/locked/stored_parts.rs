//! The parts of a value stored into the locked value that are stored as themselves
//! (`super::stores` `transferable`, `carry`): a resource without `clone()` among them must be the
//! last reference to it (`super::resources`, #2613).

use super::stores::{is_copy, unshared};
use super::summary::outer_mode;
use crate::body::places::is_place;
use crate::ctx::Ctx;
use crate::hir::{Expr, ExprKind as E, StmtKind as S, TyId, UseMode};

/// The parts of `e` stored as themselves where `e` is stored, with the type each is stored at:
/// `e`, or for a value built from its parts, those parts: a constructor's arguments it takes
/// owned (a borrowed one is only read), the elements of an array or tuple literal, the fields of
/// an object literal, the payload of a union's variant, either branch of a conditional, and the
/// resources a call returning one is given, through upcasts, options and interface values.
pub(super) fn stored_parts<'e>(
    cx: &mut Ctx,
    e: &'e Expr,
    at: TyId,
    out: &mut Vec<(&'e Expr, TyId)>,
) {
    let x = unshared(e);
    match &x.kind {
        // The type it is stored at (`r: R2` into an `R | null` field) owns the resource too.
        E::Upcast(inner) | E::WrapSome(inner) | E::ToDyn { expr: inner, .. } => {
            stored_parts(cx, inner, at, out)
        }
        E::ArrayLit(xs) | E::Tuple(xs) | E::Variant { args: xs, .. } => {
            xs.iter().for_each(|x| stored_parts(cx, x, x.ty, out))
        }
        E::AdtLit { fields, .. } => fields.iter().for_each(|x| stored_parts(cx, x, x.ty, out)),
        E::New { args, .. } => args
            .iter()
            // A borrowed place is passed as it is (a share of one, or a moved one, is taken).
            .filter(|a| !is_place(a) || outer_mode(a) == Some(UseMode::Move))
            .for_each(|a| stored_parts(cx, a, a.ty, out)),
        // Either branch's value.
        E::If { then, els, .. } => {
            stored_parts(cx, then, at, out);
            stored_parts(cx, els, at, out);
        }
        E::Match { arms, .. } => arms.iter().for_each(|a| stored_parts(cx, &a.body, at, out)),
        E::Block(b) => match &b.value {
            // An array spread's desugaring (`{ let out = …; out.push(a); for (e of xs)
            // out.push(e); out }`, body/expr/spread_array.rs): what it pushes, and the arrays it
            // walks, whose elements it pushes.
            Some(v) if matches!(v.kind, E::Local(..)) => {
                for st in &b.stmts {
                    match &st.kind {
                        S::ForOf { iter, .. } => stored_parts(cx, iter, iter.ty, out),
                        S::Expr(c) => {
                            if let E::Call { args, .. } = &c.kind {
                                for a in args.iter().skip(1) {
                                    stored_parts(cx, a, a.ty, out);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                out.push((e, at));
            }
            Some(v) => stored_parts(cx, v, at, out),
            None => out.push((e, at)),
        },
        // A call whose result may hold a resource may hold the resources it is given (summaries
        // don't follow a function's result: `wrap(r)`, `[...rs]`), all but an explicit copy. As
        // a constructor's, an argument it only borrows is not given: the call can only read it,
        // so the result holds a fresh value (`fresh(r)`, `m.next()`, `rs.map(…)`).
        E::Call { args, .. } if !is_copy(cx, x) && cx.owns_uncopyable(x.ty) => {
            out.push((e, at));
            for a in args {
                let borrowed = is_place(a) && outer_mode(a) != Some(UseMode::Move);
                if cx.owns_uncopyable(a.ty) && !borrowed {
                    stored_parts(cx, a, a.ty, out);
                }
            }
        }
        _ => out.push((e, at)),
    }
}
