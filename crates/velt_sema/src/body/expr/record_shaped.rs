//! Shaped record literals (#379 records part 1; std/lang/hooks/record_shaped.velt, velt_vir
//! `lower/record_shaped.rs`, docs/internals/design/record.md "Shaped records"): a literal of the
//! program's own code that builds a `Record<string, V>` with keys written as names or string
//! literals is `recordShapedNew(recordShapeOf("a", "b"), [x, y])`, its keys a static the compiler
//! makes and its values a slot array, instead of a map filled by one `[RECORD_SET]` per key.
//!
//! The values are those the literal's `[RECORD_SET]` calls checked (`record_literal_entries`):
//! the literal is checked as before, with every diagnostic, and then rewritten. A literal keeps
//! its map when a key is computed (`[k]`), a symbol (`[Symbol.iterator]` too), an array index
//! (`"0"`: Node lists those first), `__proto__` or written twice, when it has a spread, an
//! accessor or a method, or more than [`SHAPE_MAX`] keys.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::ctx::Item;
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, Lit, StmtKind as S, TyId, TyKind};

/// The most keys a literal's shape has: a lookup scans them, comparing strings, which beats a
/// hash probe up to 8 keys and loses at 16 (bench/records/shape_scan.velt).
pub(crate) const SHAPE_MAX: usize = 8;

impl FnCx<'_, '_> {
    /// The literal `props` of the program's code that `stmts` builds as a record of type `ty`
    /// keyed by `k` (`let t = new Record()`, then a `[RECORD_SET]` call per key), built shaped
    /// instead, from the values those calls checked. `None`: the literal can't have a shape, and
    /// `stmts` is as it was.
    pub(super) fn shaped_record_literal(
        &mut self,
        k: TyId,
        ty: TyId,
        props: &[ast::ObjectProp],
        stmts: &mut Vec<hir::Stmt>,
        span: Span,
    ) -> Option<hir::Expr> {
        if k != self.cx.ty.str_
            || self.cx.scopes[self.module].is_std
            || props.is_empty()
            || props.len() > SHAPE_MAX
            || stmts.len() != props.len() + 1
        {
            return None;
        }
        let mut keys: Vec<String> = vec![];
        for p in props {
            let name = match p {
                ast::ObjectProp::KeyValue(name, _) | ast::ObjectProp::Shorthand(name) => name,
                ast::ObjectProp::Spread(_) | ast::ObjectProp::Method(_) => return None,
            };
            // `[k]` and `[Symbol.iterator]` (a well-known symbol, which isn't "computed") both
            // start with `[`; so does a quoted key like `"[x]"`, which keeps its map too.
            let plain = !name.name.starts_with('[')
                && name.name != "__proto__"
                && crate::property_order::array_index(&name.name).is_none()
                && !keys.contains(&name.name);
            if !plain {
                return None;
            }
            keys.push(name.name.clone());
        }
        let TyKind::Adt(_, args) = self.cx.ty.kind(ty).clone() else {
            return None;
        };
        let v = *args.get(1)?;
        // Each statement after the `let` is a key's `[RECORD_SET]`: receiver, key, value.
        let sets = stmts[1..].iter().all(|s| {
            matches!(&s.kind, S::Expr(e) if matches!(&e.kind, H::Call { callee: Callee::Def(..), args } if args.len() == 3))
        });
        if !sets {
            return None;
        }
        let Some(Item::Def(new)) = self.cx.std_def(velt_common::std_hook!(record_shaped_new))
        else {
            return None;
        };
        let mut values = Vec::with_capacity(keys.len());
        for s in stmts.drain(..).skip(1) {
            if let S::Expr(hir::Expr {
                kind: H::Call { mut args, .. },
                ..
            }) = s.kind
            {
                values.extend(args.pop());
            }
        }
        let str_ = self.cx.ty.str_;
        let lits = (keys.into_iter())
            .map(|key| self.mk(H::Lit(Lit::Str(key)), str_, span))
            .collect();
        let shape = self.intrinsic(Intrinsic::RecordShapeOf, lits, self.cx.ty.u64, span);
        let array = self.cx.ty.intern(TyKind::Array(v));
        let slots = self.mk(H::ArrayLit(values), array, span);
        let call = H::Call {
            callee: Callee::Def(new, vec![v]),
            args: vec![shape, slots],
        };
        Some(self.mk(call, ty, span))
    }
}
