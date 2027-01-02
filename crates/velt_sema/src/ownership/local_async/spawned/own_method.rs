//! An object literal's own method: `o.bump()` of `{ n: 0, bump() { this.n += 1; } }`. The literal has
//! a class that sema makes for it, whose field `bump` holds the function, and the call reads it there
//! and gives it the object first. In the function `this` is the literal's interface, and its fields
//! are read through that ([`field_read`]).

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, LocalId, StmtKind as S, TyKind};
use crate::ownership::patch::sole_method;

use super::flow::{member, place, Flow};
use super::touched::Into;
use super::{unshared, Whose};

/// The function the call `callee(args)` of an object literal's own method runs, where every literal of
/// that class has the same one, and nothing else is stored in the field; and the method's name.
pub(in super::super) fn own_method(
    cx: &Ctx,
    callee: &Callee,
    args: &[Expr],
) -> Option<(DefId, String)> {
    let Callee::Indirect(f) = callee else {
        return None;
    };
    let (E::Field { base, index, .. }, this) = (&f.kind, args.first()?) else {
        return None;
    };
    let TyKind::Adt(d, _) = cx.ty.kind(base.ty) else {
        return None;
    };
    let lits = super::super::WholeProgram::known_literals(cx)?;
    match lits.methods.get(&(*d, *index))?.as_deref()? {
        &[g] if place(cx, base).is_some() && place(cx, base) == place(cx, this) => {
            Some((g, member(cx, base.ty, *index)))
        }
        _ => None,
    }
}

/// Argument `i` of such a call as the parameter of the function: the object as its `this`.
pub(super) fn given(cx: &Ctx, callee: &Callee, args: &[Expr], i: usize) -> Option<Into> {
    let (g, _) = own_method(cx, callee, args)?;
    let Some(Def::Fn(f)) = &cx.defs[g.0 as usize] else {
        return None;
    };
    f.params.get(f.captures.len() + i).map(|p| (g, p.local))
}

/// The object, and the name of its field, that `e` reads through an interface which one class has
/// (`this.xs` in an object literal's own method): a getter that does nothing else.
pub(super) fn field_read<'e>(cx: &Ctx, e: &'e Expr) -> Option<(&'e Expr, String)> {
    let E::Call { callee, args } = &e.kind else {
        return None;
    };
    let (Callee::Dyn { .. }, [of]) = (callee, args.as_slice()) else {
        return None;
    };
    match only_statement(cx, callee, args)? {
        S::Return(Some(read)) => own_field(cx, unshared(read)).map(|name| (of, name)),
        _ => None,
    }
}

/// Does the call `callee(args)` put the part of its object (`fields` of `v`) back that a local of the
/// body of `flow` was given (`this.part.n += 1` through an interface: the part is read, changed and
/// written again)? The change is the local's.
pub(super) fn puts_back(
    cx: &Ctx,
    flow: &Flow,
    callee: &Callee,
    args: &[Expr],
    (v, fields): (Whose, &[String]),
) -> bool {
    let Some(E::Local(l, _)) = args.get(1).map(|a| &unshared(a).kind) else {
        return false;
    };
    let Some(part) = flow.part_of(*l, v).filter(|_| !flow.reassigned(*l)) else {
        return false;
    };
    field_written(cx, callee, args).is_some_and(|name| part.split_last() == Some((&name, fields)))
}

/// The name of the field that the call `callee(args)` through such an interface gives its second argument
/// (the setter of `this.part = p`).
fn field_written(cx: &Ctx, callee: &Callee, args: &[Expr]) -> Option<String> {
    let (Callee::Dyn { .. }, [_, _]) = (callee, args) else {
        return None;
    };
    match only_statement(cx, callee, args)? {
        S::Expr(e) => match &e.kind {
            E::Assign { place, value }
                if matches!(unshared(value).kind, E::Local(LocalId(1), _)) =>
            {
                own_field(cx, place)
            }
            _ => None,
        },
        _ => None,
    }
}

/// The one statement of the one method that the call `callee(args)` through an interface may run.
fn only_statement<'c>(cx: &'c Ctx, callee: &Callee, args: &[Expr]) -> Option<&'c S> {
    let Some(Def::Fn(f)) = &cx.defs[sole_method(cx, callee, args)?.0 as usize] else {
        return None;
    };
    match f.body.block.stmts.as_slice() {
        [only] => Some(&only.kind),
        _ => None,
    }
}

/// The name of the field of its own object that a method reads or writes as `e`.
fn own_field(cx: &Ctx, e: &Expr) -> Option<String> {
    match &e.kind {
        E::Field { base, index, .. } if matches!(base.kind, E::Local(LocalId(0), _)) => {
            Some(member(cx, base.ty, *index))
        }
        _ => None,
    }
}
