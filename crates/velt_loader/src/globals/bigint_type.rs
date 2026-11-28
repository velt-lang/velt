//! The type `bigint` is velt/math's `BigInt` (sema `resolve`): a module that names the type loads
//! the `BigInt` global (std/prelude/global/bigint.velt) whatever it binds itself, as the type
//! has no other meaning.

use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

/// Whether `module` names the type `bigint`.
pub(super) fn names_bigint(module: &ast::Module) -> bool {
    struct Find(bool);
    impl<'a> Visit<'a> for Find {
        fn ty(&mut self, t: &'a ast::TypeExpr) {
            if let ast::TypeExprKind::Named { path, .. } = &t.kind {
                self.0 |= matches!(path.as_slice(), [id] if id.name == "bigint");
            }
        }
    }
    let mut find = Find(false);
    visit::walk_module(module, &mut find);
    find.0
}
