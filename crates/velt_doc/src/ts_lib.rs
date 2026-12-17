//! Where TypeScript's `lib` asks more than Velt's prelude of a declaration that names its types:
//! - its `Record` takes keys that are a `PropertyKey` (TS2344 otherwise), where Velt's takes any
//!   `K`, so a type parameter as the key is written `K & PropertyKey`, the same keys for every `K`
//!   a record can have;
//! - some of its interfaces have members Velt's lack ([`RICHER_IN_TS`]), so a class's
//!   `implements` leaves those out: TypeScript would require the members of the class.

use velt_syntax::ast::{GenericParam, TypeExpr, TypeExprKind};

use crate::ts::TsPrinter;

/// TypeScript's interfaces with members Velt's of the same name lack: `IteratorObject` has
/// ES2025's iterator helpers (`map`, `filter`, `take`, …), Velt's is `Iterator` and `Iterable`.
const RICHER_IN_TS: &[&str] = &["IteratorObject"];

impl TsPrinter<'_> {
    /// Is `t` a type parameter in scope, written alone (`K`)?
    pub(crate) fn is_type_param(&self, t: &TypeExpr) -> bool {
        matches!(&t.kind, TypeExprKind::Named { path, args }
            if args.is_empty() && path.len() == 1
                && self.scope.borrow().iter().any(|s| *s == path[0].name))
    }

    /// `Record<K & PropertyKey, V>` for the type parameter `key` and the value type `value`.
    pub(crate) fn record_by_param(&self, key: &TypeExpr, value: &TypeExpr) -> String {
        format!("Record<{} & PropertyKey, {}>", self.ty(key), self.ty(value))
    }

    /// `class Name<T> extends Base implements A, B` (a struct is a class; also `interface`),
    /// without the interfaces of [`RICHER_IN_TS`] after `implements`.
    pub(crate) fn type_header(
        &self,
        keyword: &str,
        name: &str,
        generics: &[GenericParam],
        extends: &[TypeExpr],
        implements: &[TypeExpr],
    ) -> String {
        let mut out = format!("{keyword} {name}{}", self.generics(generics));
        for (word, list) in [("extends", extends), ("implements", implements)] {
            let tys: Vec<String> = (list.iter())
                .filter(|t| word == "extends" || !richer_in_ts(t))
                .map(|t| self.operand(t))
                .collect();
            if !tys.is_empty() {
                out.push_str(&format!(" {word} {}", tys.join(", ")));
            }
        }
        out
    }
}

/// Is `t` one of [`RICHER_IN_TS`] (with any type arguments)?
fn richer_in_ts(t: &TypeExpr) -> bool {
    matches!(&t.kind, TypeExprKind::Named { path, .. }
        if path.len() == 1 && RICHER_IN_TS.contains(&path[0].name.as_str()))
}
