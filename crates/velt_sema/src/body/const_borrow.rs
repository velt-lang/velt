//! `const x = <place>` where the place's value cannot be moved out — a field of a class instance
//! (`const left = node.left`) or an array element (`const row = grid[i]`) of a non-Copy type —
//! binds `x` by reference, like a `for...of` element, instead of being "cannot move a field out
//! of a class instance". In JS both names see the same object, so reads agree; the exclusive
//! check (`crate::ownership::exclusive`) rejects changing the place while `x` is in scope.
//! `const me = this` in a method or constructor binds `me` by reference too: it names the
//! object `this` points to, and sharing it would make the class reference-counted.

use velt_common::Span;
use velt_syntax::ast;

use super::places::is_place;
use super::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, PatKind as P, StmtKind as S, TyId, UseMode};

impl FnCx<'_, '_> {
    /// Declare `const name = init` by reference when its initializer is such a place; `None`
    /// hands the checked initializer (as a move) back to the ordinary declaration.
    pub(super) fn borrowed_const(
        &mut self,
        v: &ast::VarDecl,
        name: &ast::Ident,
        ann: Option<TyId>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) -> Result<(), Option<hir::Expr>> {
        if let Some(e) = v
            .init
            .as_ref()
            // In an async function or generator the load is counted (its section closes at each
            // suspension, velt_vir `epoch_sections.rs`): bound as a value.
            .filter(|e| {
                v.kind == ast::VarKind::Const
                    && is_load(e)
                    && !self.f.is_async
                    && self.f.yield_ty.is_none()
            })
        {
            return self.borrowed_load(v, e, name, ann, span, out);
        }
        let Some(e) = v.init.as_ref().filter(|e| {
            v.kind == ast::VarKind::Const
                && (is_member_or_index(e) || (self.cx.held_borrows && is_this(e)))
        }) else {
            return Err(None);
        };
        let mut h = match ann {
            // Stored into the variable's site (`throws::fn_flows`).
            Some(t) => {
                let site =
                    (v.ty.as_ref()).and_then(|w| self.cx.site_in(w.span, t).or(Some(w.span)));
                self.stored_into(site, |s| s.expr_coerce(e, t, Want::Borrow))
            }
            None => self.copy_init(e, name, Want::Borrow),
        };
        let ty = ann.unwrap_or(h.ty);
        let pinned = is_place(&h)
            && !self.cx.is_copy(ty)
            && !self.cx.is_string_value(ty)
            && (self.pinned_place(&h) || self.is_this_local(&h));
        if pinned && self.is_this_local(&h) {
            self.cx.held_borrows_used = true;
        }
        if !pinned {
            match &mut h.kind {
                // A widened promise owns the promise it wraps: that place is moved (and a field
                // or element can't be).
                H::Call {
                    callee: hir::Callee::Intrinsic(hir::Intrinsic::PromiseWiden),
                    args,
                } => self.force_move(&mut args[0]),
                _ => self.force_move(&mut h),
            }
            // `const t = K!.a`: a part of a module constant evaluated at each use.
            self.per_use_taken(e, ty);
            return Err(Some(h));
        }
        let local = self.declare_local_mut(name, ty, LocalKind::Bind, false);
        self.f.const_refs.insert(local);
        self.note_checked_copy(local, ann.is_none(), Some(e));
        self.note_this_alias(
            (local, name.span),
            LocalKind::Const,
            v.ty.as_deref(),
            Some(&h),
        );
        let pat = self.pat(P::Binding(local, UseMode::Borrow), ty, name.span);
        Self::push(
            out,
            S::LetPat {
                pat: Box::new(pat),
                init: Box::new(h),
            },
            span,
        );
        Ok(())
    }

    /// `const c = a.load()` of an `Atomic` of a `shared` value binds `c` by reference: the load
    /// is uncounted, and its reference stays valid (atomics.md "References"). Any other
    /// `.load()` call goes back to the ordinary declaration.
    fn borrowed_load(
        &mut self,
        v: &ast::VarDecl,
        e: &ast::Expr,
        name: &ast::Ident,
        ann: Option<TyId>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) -> Result<(), Option<hir::Expr>> {
        // Checked as the ordinary declaration checks it (`simple_decl`), which gets it back when
        // it is no reference load.
        let h = match ann {
            Some(t) if v.ty.as_deref().is_some_and(crate::body::is_readonly_array) => {
                let h = self.expr(e, Some(t), Want::Move);
                self.readonly_array_arg(h, t)
            }
            Some(t) => {
                let site =
                    (v.ty.as_ref()).and_then(|w| self.cx.site_in(w.span, t).or(Some(w.span)));
                self.stored_into(site, |s| s.expr_coerce(e, t, Want::Move))
            }
            None => self.copy_init(e, name, Want::Move),
        };
        let reference = match &h.kind {
            H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::AtomicLoad),
                args,
            } => args.first().is_some_and(|a| {
                self.cx
                    .atomic_value(a.ty)
                    .is_some_and(|t| self.cx.atomic_ref(t))
            }),
            _ => false,
        };
        if !reference {
            return Err(Some(h));
        }
        let ty = ann.unwrap_or(h.ty);
        let local = self.declare_local_mut(name, ty, LocalKind::Bind, false);
        self.f.const_refs.insert(local);
        self.note_checked_copy(local, ann.is_none(), Some(e));
        let pat = self.pat(P::Binding(local, UseMode::Borrow), ty, name.span);
        Self::push(
            out,
            S::LetPat {
                pat: Box::new(pat),
                init: Box::new(h),
            },
            span,
        );
        Ok(())
    }

    /// Is `h` the method's or constructor's own `this` (an object: `const me = this` names the
    /// same object, so it refers to `this` instead of sharing it; `ownership::exclusive`
    /// makes it a share where the two names are used together)?
    fn is_this_local(&self, h: &hir::Expr) -> bool {
        matches!(h.kind, H::Local(l, _) if self.local_kind(l) == LocalKind::This)
            && self.cx.class_of(h.ty).is_some()
    }

    /// Is place `h` rooted at a local (not a temporary) and does it go through a class instance
    /// or an array element (so its value cannot be moved out)?
    fn pinned_place(&self, h: &hir::Expr) -> bool {
        let mut cur = h;
        let mut pinned = false;
        loop {
            match &cur.kind {
                H::Local(..) => return pinned,
                H::Index { base, .. } => {
                    pinned = true;
                    cur = base;
                }
                H::Field { base, .. } => {
                    pinned |= self.cx.class_of(base.ty).is_some();
                    cur = base;
                }
                H::UnwrapSome(base, _)
                | H::UnwrapVariant { expr: base, .. }
                | H::Downcast(base) => cur = base,
                _ => return false,
            }
        }
    }
}

fn is_this(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::This => true,
        ast::ExprKind::Paren(inner) => is_this(inner),
        _ => false,
    }
}

/// `x.load(…)`: a call that may be an `Atomic`'s load.
fn is_load(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Call { callee, .. } => matches!(&callee.kind,
            ast::ExprKind::Member { prop, optional: false, .. } if prop.name == "load"),
        ast::ExprKind::Paren(inner) => is_load(inner),
        _ => false,
    }
}

fn is_member_or_index(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Member {
            optional: false, ..
        }
        | ast::ExprKind::Index {
            optional: false, ..
        } => true,
        ast::ExprKind::Paren(inner) => is_member_or_index(inner),
        _ => false,
    }
}
