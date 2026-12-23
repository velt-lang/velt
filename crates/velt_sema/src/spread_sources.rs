//! The source of a spread that may be a typed proxy (`body/expr/spread_proxy.rs`), as lowering
//! reads it (velt_vir `spread_source.rs`): `const <source> = <proxy> ? <fields> as T : x`, where
//! `<fields>` is a list of each of `T`'s fields' key and value (std's `proxySpreadFields`). The
//! variable holds `x` itself, not counted, or an object made of the list. That object has only
//! what the spread reads of it ([`reads`]).

use rustc_hash::FxHashSet;

use crate::hir::{Callee, Expr, ExprKind as H, Intrinsic, LocalId, Stmt};
use crate::visit_ref;

/// The variable's name.
pub const NAME: &str = "<source>";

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
        } if args.len() == 1 => Some(Source {
            proxy: cond,
            fields: &args[0],
            ty: copy.ty,
            plain: els,
        }),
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
    /// The object itself is read, in a generic body's spread (`Intrinsic::SpreadObject`): any
    /// field.
    pub whole: bool,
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
            if let H::Call {
                callee: Callee::Intrinsic(Intrinsic::SpreadObject),
                args,
            } = &e.kind
            {
                self.out.whole |= args.iter().any(|a| is_source(a, self.local));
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

/// `fields` with the call's names (its second argument, empty in a generic body) replaced by
/// those of the instance's `keys`.
pub fn with_names(fields: &Expr, keys: &[String]) -> Expr {
    let mut e = fields.clone();
    if let H::Call { args, .. } = &mut e.kind {
        if let Some(names) = args.get_mut(1) {
            names.kind = H::Lit(crate::hir::Lit::Str(key_list(keys)));
        }
    }
    e
}

/// `keys` as one string, which std's hooks take apart (`keyList`): each with its length before it.
pub fn key_list(keys: &[String]) -> String {
    let one = |k: &String| format!("{}:{k}", k.encode_utf16().count());
    keys.iter().map(one).collect()
}

/// Is the place `e` the object in the variable `local`?
pub fn is_source(e: &Expr, local: LocalId) -> bool {
    match &e.kind {
        H::Local(l, _) => *l == local,
        H::UnwrapSome(x, _) => is_source(x, local),
        _ => false,
    }
}
