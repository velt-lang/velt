//! The warning at a write to an object that a cast through `any` copied (#8084): `const x = o as T` is the
//! object `o` holds only where a view of it at `T` works (`crate::view_refusal`). At another type, one
//! with a number of another size or a function of other parameters, `x` is an object of its own, and what
//! is written to it is lost for `o`, where Node has one object.
//!
//! The program still builds, and it says so only where the loss is certain to be seen: `x.f = v` is a
//! statement, `o.f` is read by that name in a later statement of the same block, and `o` is used in no
//! other way in between (it may be written there, or by who it is handed to). Both are constants. A part
//! of `x` (`x.p.f = v`) may be shared with `o`: a write to one says nothing.

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::extra_keys::named::{CastFrom, Constant};
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, Lit, LocalDef, Stmt, StmtKind,
    TyKind,
};
use crate::visit_ref::{self, Visit};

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
    let mut lost: Vec<(CastFrom, Span)> = vec![];
    for d in (0..cx.defs.len() as u32).map(DefId) {
        let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
            continue;
        };
        if !crate::any_iface_sites::std_def(cx, d) {
            let mut blocks = Blocks {
                cx,
                locals: &f.body.locals,
                copies: &copies,
                lost: &mut lost,
            };
            visit_ref::block(&f.body.block, &mut blocks);
        }
    }
    for (c, span) in lost {
        let to = cx.display(c.to);
        let msg = format!(
            "this write is lost for the object that was cast: the value of type `{to}` is a copy of it"
        );
        let note = "a number of another size or a function of other parameters is stored in another way, so \
                    the cast makes a new object, where Node keeps the one. Write to the object that was \
                    cast, or cast it to a type with the fields it has";
        cx.error(Diagnostic::warning(msg, span).with_note(note));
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

/// The constant `e` names in code with these locals.
fn constant(e: &Expr, locals: &[LocalDef]) -> Option<Constant> {
    match e.kind {
        E::Local(l, _) => Some(Constant::Local(locals.get(l.0 as usize)?.span)),
        E::Global(g) => Some(Constant::Global(g)),
        _ => None,
    }
}

/// Finds the lost writes among the statements of each block.
struct Blocks<'a> {
    cx: &'a Ctx<'a>,
    locals: &'a [LocalDef],
    copies: &'a [CastFrom],
    lost: &'a mut Vec<(CastFrom, Span)>,
}

impl Visit for Blocks<'_> {
    fn block(&mut self, b: &Block) {
        for (i, s) in b.stmts.iter().enumerate() {
            let Some((cast, field, span)) = self.write(s) else {
                continue;
            };
            let mut next = Uses {
                of: cast.of,
                locals: self.locals,
                field: &field,
                read: std::ptr::null(),
                found: None,
            };
            for s in &b.stmts[i + 1..] {
                visit_ref::stmt(s, &mut next);
            }
            if let Some(e) = &b.value {
                visit_ref::expr(e, &mut next);
            }
            if next.found == Some(Use::Field) {
                self.lost.push((cast, span));
            }
        }
    }
}

impl Blocks<'_> {
    /// The copy `s` writes a field of, the field's name, and where.
    fn write(&self, s: &Stmt) -> Option<(CastFrom, String, Span)> {
        let StmtKind::Expr(e) = &s.kind else {
            return None;
        };
        let (E::Assign { place, .. } | E::CompoundAssign { place, .. }) = &e.kind else {
            return None;
        };
        let E::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let x = constant(base, self.locals)?;
        let cast = *self.copies.iter().find(|c| c.made == x)?;
        let TyKind::Adt(d, _) = self.cx.ty.kind(base.ty) else {
            return None;
        };
        let field = self.cx.adt(*d)?.fields.get(*index as usize)?;
        Some((cast, field.name.clone(), e.span))
    }
}

/// How the object is used first after the write.
#[derive(PartialEq)]
enum Use {
    /// The field that was written is read.
    Field,
    /// Any other way, which may write it.
    Other,
}

/// Looks for the first use of `of`, a read of another field of it aside.
struct Uses<'a> {
    of: Constant,
    locals: &'a [LocalDef],
    field: &'a str,
    /// The object of the field read being visited, which stands for no use of its own.
    read: *const Expr,
    found: Option<Use>,
}

impl Visit for Uses<'_> {
    fn expr(&mut self, e: &Expr) {
        if self.found.is_some() {
            return;
        }
        if let E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyGet),
            args,
        } = &e.kind
        {
            if let [of, key, ..] = &args[..] {
                if let (true, E::Lit(Lit::Str(name))) =
                    (constant(of, self.locals) == Some(self.of), &key.kind)
                {
                    self.read = of;
                    self.found = (name == self.field).then_some(Use::Field);
                    return;
                }
            }
        }
        if constant(e, self.locals) == Some(self.of) && !std::ptr::eq(e, self.read) {
            self.found = Some(Use::Other);
        }
    }
}
