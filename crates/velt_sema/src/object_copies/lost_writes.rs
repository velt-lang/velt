//! The warning at a write to an object that a cast through `any` copied (#8084): `const x = o as T` is the
//! object `o` holds only where a view of it at `T` works (`crate::view_refusal`). At another type, one
//! with a number of another size or a function of other parameters, `x` is an object of its own, and what
//! is written to it is lost for `o`, where Node has one object. The program still builds: it says so only
//! where both are constants of one body and `o` is read after the write.

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::extra_keys::named::{CastFrom, Constant};
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, Lit, TyKind};
use crate::visit_ref;

/// A write to a field of a copy: the cast it is of, the field's name.
struct Write {
    cast: usize,
    field: String,
    span: Span,
}

/// A read of an `o`: of one member of it, or (`None`) of all.
struct Read {
    of: Constant,
    member: Option<String>,
    span: Span,
}

/// Once the check is over, which knows what views the program has.
pub(crate) fn warn(cx: &mut Ctx) {
    if cx.added_keys.cast_from.is_empty() || cx.added_keys.proxies {
        return;
    }
    let casts = std::mem::take(&mut cx.added_keys.cast_from);
    let copies: Vec<CastFrom> = (casts.iter().copied())
        .filter(|c| is_copy(cx, *c))
        .collect();
    cx.added_keys.cast_from = casts;
    if copies.is_empty() {
        return;
    }
    let mut lost: Vec<(CastFrom, Write)> = vec![];
    for d in (0..cx.defs.len() as u32).map(DefId) {
        if crate::any_iface_sites::std_def(cx, d) {
            continue;
        }
        let (writes, reads) = found_in(cx, d, &copies);
        for w in writes {
            let c = copies[w.cast];
            let read = reads.iter().any(|r| {
                r.of == c.of
                    && r.span.file == w.span.file
                    && r.span.lo >= w.span.hi
                    && r.member.as_ref().is_none_or(|m| *m == w.field)
            });
            if read {
                lost.push((c, w));
            }
        }
    }
    for (c, w) in lost {
        let to = cx.display(c.to);
        let msg = format!(
            "this write is lost for the object that was cast: the value of type `{to}` is a copy of it"
        );
        let note = "a number of another size or a function of other parameters is stored in another way, so \
                    the cast makes a new object, where Node keeps the one. Write to the object that was \
                    cast, or cast it to a type with the fields it has";
        cx.error(Diagnostic::warning(msg, w.span).with_note(note));
    }
}

/// Is the value of such a cast another object than the one it is of?
fn is_copy(cx: &mut Ctx, c: CastFrom) -> bool {
    let (from, to) = (cx.view_core(c.from), cx.view_core(c.to));
    let object = |cx: &Ctx, t| matches!(cx.ty.kind(t), TyKind::Adt(d, _) if crate::extra_keys::keeps(cx, *d));
    object(cx, from)
        && object(cx, to)
        && !cx.one_type(from, to)
        && !cx.object_impls.views.accepted.contains(&(from, to))
}

/// The writes to such copies and the reads of what they are of, in the code of `d`.
fn found_in(cx: &Ctx, d: DefId, copies: &[CastFrom]) -> (Vec<Write>, Vec<Read>) {
    let (mut writes, mut reads) = (vec![], vec![]);
    // The places read as the object of a member read, which stand for that read alone.
    let mut within: Vec<Span> = vec![];
    let constant = |e: &Expr| match e.kind {
        E::Local(l, _) => Some(Constant::Local(Some(d), l)),
        E::Global(g) => Some(Constant::Global(g)),
        _ => None,
    };
    visit_ref::def_exprs(cx, d, &mut |e: &Expr| match &e.kind {
        E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
            let Some((root, field)) = root_field(cx, place) else {
                return;
            };
            let cast = constant(root).and_then(|x| copies.iter().position(|c| c.made == x));
            if let Some(cast) = cast {
                writes.push(Write {
                    cast,
                    field,
                    span: e.span,
                });
            }
        }
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyGet),
            args,
        } => {
            let [of, key, ..] = &args[..] else { return };
            if let (Some(c), E::Lit(Lit::Str(name))) = (constant(of), &key.kind) {
                within.push(of.span);
                reads.push(Read {
                    of: c,
                    member: Some(name.clone()),
                    span: e.span,
                });
            }
        }
        _ => {
            if let Some(of) = constant(e).filter(|_| !within.contains(&e.span)) {
                if copies.iter().any(|c| c.of == of) {
                    reads.push(Read {
                        of,
                        member: None,
                        span: e.span,
                    });
                }
            }
        }
    });
    (writes, reads)
}

/// The variable whose field, or a part of it, the place `e` is, and the field's name.
fn root_field<'e>(cx: &Ctx, mut e: &'e Expr) -> Option<(&'e Expr, String)> {
    loop {
        let (base, index) = match &e.kind {
            E::Field { base, index, .. } => (base, *index),
            E::Index { base, .. } => {
                e = base;
                continue;
            }
            _ => return None,
        };
        if matches!(base.kind, E::Local(..) | E::Global(_)) {
            let TyKind::Adt(d, _) = cx.ty.kind(base.ty) else {
                return None;
            };
            let name = cx.adt(*d)?.fields.get(index as usize)?.name.clone();
            return Some((base, name));
        }
        e = base;
    }
}
