//! `p = { ...p, f: v }`: a struct stored back over itself with one field replaced (#4337).
//! Sema builds the literal from `p`'s fields, cloning each one that isn't `Copy` (a string,
//! an array), and the store drops the old struct: an update of one field costs a clone and a
//! drop of every other field. When nothing the update evaluates can change `p`, it is the store
//! of `v` into `p.f`, which drops only the old `f`.
//!
//! Taken only when all of these hold, else the assignment is lowered as written:
//! - `p` is an element or a field path (`a[i]`, `this.entries[e]`, `s.inner`), not a variable
//!   (a local's spread already moves its fields), and the literal reads the same place
//!   (`append::same_place`: the same variables, fields and constant or variable indices);
//! - `p`'s type is declared with `struct` (not a C struct): a value whose fields are readonly,
//!   so nothing else holds or watches it. Any other object type (a `type` alias, an interface,
//!   an inline object type, a class) may be boxed and shared, or be a `Proxy` with a `set`
//!   trap, and its spread makes a new object that a held reference must not see;
//! - no field or element on the path to `p` is read from a value of a proxiable type: a store
//!   through a typed proxy runs its `set` trap with the whole new value (#4383);
//! - the literal is a struct of `p`'s own type, with no statements around it (a property
//!   evaluated into a temporary, an optional field set afterwards), each field but one read
//!   from the same field of `p`;
//! - `v` is a literal or a local (shared, wrapped as optional or upcast): its evaluation runs
//!   no code, so it can neither write `p` nor the variables `p`'s indices read, nor fail, and
//!   the order of what the program can observe is unchanged.
//!
//! The field store checks the index as the read of `p` did, before the store; it is a struct
//! field store, never an append at an array's length.

use velt_sema::hir::{self, Callee, ExprKind as K, Intrinsic, UseMode};

use super::append::same_place;
use super::FnLower;

impl FnLower<'_, '_> {
    /// For `place = { ...place, f: v }` (module docs): the target `place.f` and `v`.
    pub(super) fn spread_update<'v>(
        &mut self,
        place: &hir::Expr,
        value: &'v hir::Expr,
    ) -> Option<(hir::Expr, &'v hir::Expr)> {
        if !matches!(place.kind, K::Index { .. } | K::Field { .. })
            || value.ty != place.ty
            || !self.cx.value_struct(place.ty)
            || self.cx.c_struct(place.ty)
            || self.through_proxiable(place)
        {
            return None;
        }
        let K::AdtLit {
            fields,
            converted: hir::Conversion::No,
            ..
        } = &value.kind
        else {
            return None;
        };
        let (mut replaced, mut read) = (None, None);
        for (j, f) in fields.iter().enumerate() {
            if let Some(base) = read_of_field(f, place, j as u32) {
                read = read.or(Some(base));
                continue;
            }
            // A nested struct updated the same way (`{ ...p, s: { ...p.s, f: v } }`) is the
            // update of `p.s`, which the store of `p.s` takes in turn.
            if replaced.is_some()
                || !(runs_nothing(f)
                    || (self.spread_update(&field_of(place, j as u32, f), f)).is_some())
            {
                return None;
            }
            replaced = Some(j);
        }
        // The store goes through the place as the literal's first read wrote it, so a bad index
        // stops the program where it did (that read's position); a literal that reads no field
        // of `place` never evaluated it, and stays as written.
        let (j, read) = (replaced?, read?);
        let v = &fields[j];
        Some((field_of(read, j as u32, v), v))
    }

    /// Is a field or element on the path to `place` read from a value of a proxiable type?
    /// Its store goes through the proxy's `set` trap (`proxy_assign`), with the whole new
    /// value, as Node's runs it (#4383).
    fn through_proxiable(&mut self, place: &hir::Expr) -> bool {
        match &place.kind {
            K::Field { base, .. } | K::Index { base, .. } => {
                let bty = self.sub(base.ty);
                self.cx.proxiable(bty) || self.through_proxiable(base)
            }
            K::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => self.through_proxiable(&args[0]),
            _ => false,
        }
    }
}

/// Field `index` of `base` as the target of a store of `v`.
fn field_of(base: &hir::Expr, index: u32, v: &hir::Expr) -> hir::Expr {
    hir::Expr {
        kind: K::Field {
            base: Box::new(base.clone()),
            index,
            mode: UseMode::BorrowMut,
        },
        ty: v.ty,
        span: v.span,
    }
}

/// When `e` is field `index` of `place`, read as a spread reads it (copied, or shared): the
/// place as the read names it.
fn read_of_field<'e>(e: &'e hir::Expr, place: &hir::Expr, index: u32) -> Option<&'e hir::Expr> {
    match &e.kind {
        K::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => read_of_field(&args[0], place, index),
        K::Field { base, index: i, .. } if *i == index && same_place(base, place) => Some(base),
        _ => None,
    }
}

/// Does evaluating `e` run no code: a literal or a local, shared, wrapped or upcast?
fn runs_nothing(e: &hir::Expr) -> bool {
    match &e.kind {
        K::Lit(_) | K::Local(..) => true,
        K::WrapSome(inner) | K::Upcast(inner) => runs_nothing(inner),
        K::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => runs_nothing(&args[0]),
        _ => false,
    }
}
