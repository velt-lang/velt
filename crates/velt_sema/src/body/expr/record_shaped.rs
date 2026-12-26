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
//! accessor or a method, fewer than [`SHAPE_MIN`] or more than [`SHAPE_MAX`] keys, and when it
//! initializes a variable whose object the function gives another key or deletes from
//! (`body/record_writes.rs`). The props of a JSX element are such a literal too
//! (`jsx/automatic_props.rs`).

use velt_common::Span;
use velt_syntax::ast;

use super::record_call::RecordKey;
use super::setters::synth;
use crate::body::FnCx;
use crate::ctx::Item;
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, Lit, StmtKind as S, TyId, TyKind};

/// The most keys a literal's shape has: a lookup scans them, comparing strings, which beats a
/// hash probe up to 8 keys and loses at 16 (bench/records/shape_scan.velt).
pub(crate) const SHAPE_MAX: usize = 8;

/// The fewest keys a literal's shape has: one. A key a function it is passed to adds (which
/// `record_writes` doesn't see) goes last in the record's own shape, while the shape has room
/// (std `recordShapedAppend`), so a small literal that grows costs no map
/// (bench/records/grow_call2.velt); JSX props of one or two keys stay shaped through the runtime's
/// spreads and rest patterns (bench/records/spread_rest.velt).
pub(crate) const SHAPE_MIN: usize = 1;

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
            || props.len() < SHAPE_MIN
            || props.len() > SHAPE_MAX
            || stmts.len() != props.len() + 1
        {
            return None;
        }
        let names: Option<Vec<String>> = (props.iter())
            .map(|p| match p {
                ast::ObjectProp::KeyValue(name, _) | ast::ObjectProp::Shorthand(name) => {
                    Some(name.name.clone())
                }
                ast::ObjectProp::Spread(_) | ast::ObjectProp::Method(_) => None,
            })
            .collect();
        let keys = names.filter(|n| shapeable(n))?;
        // A variable it initializes that the function gives a key outside the literal (or
        // deletes from): a map from the start (`record_writes`).
        if let Some((var, at)) = &self.f.literal_binding {
            let grown = (*at == span)
                .then(|| self.f.record_writes.get(var))
                .flatten();
            if grown.is_some_and(|w| w.any || w.keys.iter().any(|k| !keys.contains(k))) {
                return None;
            }
        }
        // Each statement after the `let` is a key's `[RECORD_SET]`.
        let sets = (stmts[1..].iter()).all(|s| matches!(&s.kind, S::Expr(e) if is_set(e)));
        if !sets {
            return None;
        }
        let new = self.shaped_new()?;
        let values = (stmts.drain(..).skip(1))
            .filter_map(|s| match s.kind {
                S::Expr(set) => set_value(set),
                _ => None,
            })
            .collect();
        self.shaped_record(new, ty, (keys, values), span)
    }

    /// Std's function that makes a shaped record.
    pub(super) fn shaped_new(&mut self) -> Option<hir::DefId> {
        match self.cx.std_def(velt_common::std_hook!(record_shaped_new)) {
            Some(Item::Def(new)) => Some(new),
            _ => None,
        }
    }

    /// The shaped record of type `ty` with `keys` ([`shapeable`]) and their `values`; `new`:
    /// [`Self::shaped_new`].
    pub(super) fn shaped_record(
        &mut self,
        new: hir::DefId,
        ty: TyId,
        (keys, values): (Vec<String>, Vec<hir::Expr>),
        span: Span,
    ) -> Option<hir::Expr> {
        let TyKind::Adt(_, args) = self.cx.ty.kind(ty).clone() else {
            return None;
        };
        let v = *args.get(1)?;
        assert!(
            keys.len() == values.len(),
            "ICE: a shape of {} keys with {} values",
            keys.len(),
            values.len()
        );
        let shape = self.shape_of(keys, span);
        let array = self.cx.ty.intern(TyKind::Array(v));
        let slots = self.mk(H::ArrayLit(values), array, span);
        let call = H::Call {
            callee: Callee::Def(new, vec![v]),
            args: vec![shape, slots],
        };
        Some(self.mk(call, ty, span))
    }

    /// The static shape of `keys` (`recordShapeOf`).
    fn shape_of(&mut self, keys: Vec<String>, span: Span) -> hir::Expr {
        let str_ = self.cx.ty.str_;
        let lits = (keys.into_iter())
            .map(|key| self.mk(H::Lit(Lit::Str(key)), str_, span))
            .collect();
        self.intrinsic(Intrinsic::RecordShapeOf, lits, self.cx.ty.u64, span)
    }

    /// `rec[RECORD_TAKE_FRESH](keys[0], shape)`: the keys a rest pattern names (at least one)
    /// taken out of its copy `rec`, `shape` the static shape of all of them.
    pub(in crate::body) fn record_take_keys(
        &mut self,
        rec: hir::Expr,
        keys: &[String],
        span: Span,
    ) -> hir::Expr {
        let shape = self.shape_of(keys.to_vec(), span);
        let first = keys.first().cloned().unwrap_or_default();
        let first = synth(ast::ExprKind::Lit(ast::Lit::Str(first)), span);
        let method = velt_common::std_key!(record_take_fresh);
        self.record_call_at(
            rec,
            method,
            RecordKey::Index(&first),
            &[],
            Some(shape),
            span,
        )
    }
}

/// Can `names`, in this order, be the keys of a literal's shape (the module docs say which can't)?
pub(super) fn shapeable(names: &[String]) -> bool {
    (SHAPE_MIN..=SHAPE_MAX).contains(&names.len())
        && names.iter().enumerate().all(|(i, name)| {
            // `[k]` and `[Symbol.iterator]` (a well-known symbol, which isn't "computed") both
            // start with `[`; so does a quoted key like `"[x]"`, which keeps its map too.
            !name.starts_with('[')
                && name != "__proto__"
                && crate::property_order::array_index(name).is_none()
                && !names[..i].contains(name)
        })
}

/// Is `e` a `[RECORD_SET]` call: receiver, key, value?
pub(super) fn is_set(e: &hir::Expr) -> bool {
    matches!(&e.kind, H::Call { callee: Callee::Def(..), args } if args.len() == 3)
}

/// The value the call `set` ([`is_set`]) sets.
fn set_value(set: hir::Expr) -> Option<hir::Expr> {
    match set.kind {
        H::Call { mut args, .. } => args.pop(),
        _ => None,
    }
}
