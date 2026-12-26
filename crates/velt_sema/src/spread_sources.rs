//! The source of a spread that may be a typed proxy (`body/expr/spread_proxy.rs`), as lowering
//! reads it (velt_vir `spread_source.rs`): `const <source> = <proxy> ? <fields> as T : x`, where
//! `<fields>` is a list of each of `T`'s fields' key and value (std's `proxySpreadFields`). The
//! variable holds `x` itself, not counted, or an object made of the list. That object has only
//! what the spread reads of it ([`reads`]). Where a later part of the literal runs code, which may
//! take `x` out of where it was, the variable holds a reference of its own (`Share` of `x`): the
//! literal's key order is read when it is built, after its parts.

use rustc_hash::FxHashSet;

use crate::hir::{Callee, Expr, ExprKind as H, Intrinsic, LocalId, Stmt};
use crate::visit_ref;

/// The variable's name.
pub const NAME: &str = "<source>";

/// The variable of an object spread into a component's props for the keys their type lacks, seen as an
/// `{}` through `any` (`body/expr/jsx/whole_spread.rs`): no cast of the program's own.
pub(crate) const WHOLE: &str = "<whole spread>";

/// The parts of the source a `let` of `init` declares.
pub struct Source<'e> {
    /// Is `x` a proxy?
    pub proxy: &'e Expr,
    /// The list of fields, where it is one.
    pub fields: &'e Expr,
    /// The object type.
    pub ty: crate::hir::TyId,
    /// `x`, a place.
    pub plain: &'e Expr,
    /// The variable holds a reference of its own.
    pub held: bool,
}

/// The source `init` is, if it is one: `fields` must also have an array type (every other `AnyTo`
/// converts an `any`), which the caller knows.
pub fn source(init: &Expr) -> Option<Source<'_>> {
    let H::If { cond, then, els } = &init.kind else {
        return None;
    };
    let copy = match &then.kind {
        H::WrapSome(x) => x,
        _ => then,
    };
    match &copy.kind {
        H::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } if args.len() == 1 => {
            let (plain, held) = match &els.kind {
                H::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args,
                } if args.len() == 1 => (&args[0], true),
                _ => (&**els, false),
            };
            Some(Source {
                proxy: cond,
                fields: &args[0],
                ty: copy.ty,
                plain,
                held,
            })
        }
        _ => None,
    }
}

/// How the code after a source's `let` reads its fields.
#[derive(Default)]
pub struct Reads {
    /// The fields read, by index.
    pub read: FxHashSet<u32>,
    /// Those also asked for (`FieldPresent`): not read where the object lacks them.
    pub asked: FxHashSet<u32>,
}

/// The reads of the fields of the source `local` in the `stmts` and the `value` after its `let`.
pub fn reads(local: LocalId, stmts: &[Stmt], value: Option<&Expr>) -> Reads {
    struct Walk {
        local: LocalId,
        out: Reads,
        // The fields `FieldPresent` names, by address: it reads none.
        named: FxHashSet<*const Expr>,
    }
    impl visit_ref::Visit for Walk {
        fn expr(&mut self, e: &Expr) {
            if let H::Call {
                callee: Callee::Intrinsic(Intrinsic::FieldPresent),
                args,
            } = &e.kind
            {
                self.named.extend(args.iter().map(std::ptr::from_ref));
            }
            if let H::Field { base, index, .. } = &e.kind {
                if is_source(base, self.local) {
                    match self.named.contains(&std::ptr::from_ref(e)) {
                        true => self.out.asked.insert(*index),
                        false => self.out.read.insert(*index),
                    };
                }
            }
        }
    }
    let mut w = Walk {
        local,
        out: Reads::default(),
        named: FxHashSet::default(),
    };
    for s in stmts {
        visit_ref::stmt(s, &mut w);
    }
    if let Some(e) = value {
        visit_ref::expr(e, &mut w);
    }
    w.out
}

/// Is the place `e` the object in the variable `local`?
pub fn is_source(e: &Expr, local: LocalId) -> bool {
    match &e.kind {
        H::Local(l, _) => *l == local,
        H::UnwrapSome(x, _) => is_source(x, local),
        _ => false,
    }
}
