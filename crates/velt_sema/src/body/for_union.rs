//! `for (const x of xs)` over a union whose members, those narrowing leaves, are all arrays
//! (`Here[] | Kid[]` after `Array.isArray`): walked by position, each element read from the array
//! the union holds (`expr/union_array_view.rs`), so no array of the union of the element types is
//! made for the walk (#8403), and the loop sees what its body adds, as in JS. It is desugared as
//! the loop over an array's entries is (`for_entries.rs`):
//!
//! ```text
//! {
//!   let <index#n>: usize = 0;
//!   label: while (<index#n> < xs.length) {
//!     kind pattern = xs[<index#n>];
//!     <index#n> += 1;                            // before the body, which may `continue`
//!     { body }
//!   }
//! }
//! ```
//!
//! Only for an `xs` that holds one value while the loop runs ([`FnCx::local_stays`]). Any
//! other is read as the read-only array of the union.

use velt_syntax::ast::{self, ExprKind as E};

use super::consume::Synth;
use super::for_entries::walk_by_index;
use super::for_iter::ForOfParts;
use super::FnCx;
use crate::hir;

impl FnCx<'_, '_> {
    /// Lower `for (p of iter)` as the loop above when `iter` is a variable that holds such a
    /// union. False (nothing done) otherwise.
    pub(super) fn for_of_union(
        &mut self,
        iter: &ast::Expr,
        p: ForOfParts<'_>,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let mut xs = iter;
        while let E::Paren(inner) = &xs.kind {
            xs = inner;
        }
        let E::Ident(name) = &xs.kind else {
            return false;
        };
        // Told by the variable's type before the name is checked: almost no loop is over one.
        let Some(id) = self.lookup_local(&name.name, name.span) else {
            return false;
        };
        let ty = self.f.locals[id.0 as usize].ty;
        let ty = self.cx.ty.core(ty).unwrap_or(ty);
        if !self.union_with_array(ty) {
            return false;
        }
        let it = self.receiver_expr(iter);
        if self.array_union_elems(&it).is_none() || !self.local_stays(id, p.body) {
            return false;
        }
        let syn = Synth::new(p.span, self.f.locals.len());
        let item = ast::Expr {
            // Where a diagnostic about the element points.
            span: iter.span,
            ..syn.expr(E::Index {
                object: Box::new(xs.clone()),
                index: Box::new(syn.name(&syn.index)),
                more: vec![],
                optional: false,
            })
        };
        let walk = walk_by_index(&syn, xs.clone(), item, &p);
        let block = syn.stmt(ast::StmtKind::Block(syn.block(walk)));
        self.stmt(&block, out);
        true
    }
}
