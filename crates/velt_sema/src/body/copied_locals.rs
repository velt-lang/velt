//! Which locals are untyped copies of a narrowed value (`checked_copies`), and which reads take
//! such a value as it is.

use velt_syntax::ast;

use super::frame::Frame;
use super::FnCx;
use crate::hir::LocalId;

impl FnCx<'_, '_> {
    /// Is `e` a narrowed value read as it is where no type is expected (a module variable, a
    /// field path of one, an `r[k]`, a checked copy, a variable a closure assigns; not a field
    /// path of a local, which an untyped element reads as its payload)?
    pub(crate) fn as_is_source(&mut self, e: &ast::Expr) -> bool {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if self.is_awaited_copy(inner) || !self.may_read_cleared(inner) {
            return false;
        }
        let Some(token) = self.existing_field_token(inner) else {
            return true;
        };
        if self.cast_narrowed(token) {
            return true;
        }
        match self.token_path(token) {
            Some((root, path)) => {
                path.iter().any(|p| p.starts_with('\0')) || self.token_global_ty(root).is_some()
            }
            None => true,
        }
    }

    /// Is `value` a checked copy that a null test narrowed (`const b = st.b` after `if
    /// (st.b)`)? Its reads where the payload is needed are checked.
    pub(crate) fn narrowed_copy(&mut self, value: &ast::Expr) -> bool {
        let mut inner = value;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if !matches!(inner.kind, ast::ExprKind::Ident(_)) {
            return false;
        }
        match self.named_local(inner) {
            Some(l) => self.is_checked_copy(l) && self.is_narrowed(l),
            None => false,
        }
    }

    /// Is local `l` (of this frame, or the variable it captures) a checked copy?
    pub(crate) fn is_checked_copy(&self, l: LocalId) -> bool {
        self.captured_from(l, |f, l| f.checked_copies.contains(&l))
    }

    /// Is it a copy of an element (`moved_elements`)?
    pub(super) fn is_element_copy(&self, l: LocalId) -> bool {
        self.captured_from(l, |f, l| f.element_copies.contains(&l))
    }

    /// Does `is` hold for local `l` of this frame, or for a variable it captures, in its frame?
    pub(super) fn captured_from(&self, l: LocalId, is: impl Fn(&Frame, LocalId) -> bool) -> bool {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            if is(f, l) {
                return true;
            }
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return false,
            }
        }
        false
    }
}
