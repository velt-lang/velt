//! What a definition says, as bytes that are the same in every program that has it (#5249): its
//! encoding with the program's own numbers, of definitions, types, implementations and source
//! files, put aside in the order they come. Two definitions say the same when the bytes are the
//! same and each number put aside means the same in its program, which the reader decides (a
//! definition by its name, a type by its structure).
//!
//! Nothing here is saved. A definition (`hir::Def`) holds no hash map, whose order would follow
//! the numbers, and no AST. The numbers of type aliases (`TyOp`) and of interface slots are the
//! program's too and stay in the bytes: another number there only makes two definitions differ
//! that say the same.

use velt_common::FileId;

use super::{Codec, Reader, Writer};
use crate::hir::{Def, DefId, Expr, ExprKind, TyId};

/// A number that is the program's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Aside {
    Def(DefId),
    Ty(TyId),
    File(FileId),
    /// An interface's implementation (`hir::Program::impls`).
    Impl(u32),
}

impl Writer {
    /// Whether `a` is kept out of the bytes; it is put aside then.
    #[inline]
    pub(super) fn puts_aside(&mut self, a: Aside) -> bool {
        match &mut self.aside {
            Some(all) => {
                all.push(a);
                true
            }
            None => false,
        }
    }
}

/// The implementation a conversion to an interface names is a plain number (`ExprKind::ToDyn`):
/// it is put aside here, as the encoding of `ExprKind` has it otherwise.
impl Codec for Expr {
    fn enc(&self, w: &mut Writer) {
        let Expr { kind, ty, span } = self;
        match kind {
            ExprKind::ToDyn { expr, impl_index } if w.puts_aside(Aside::Impl(*impl_index)) => {
                w.byte(u8::MAX);
                expr.enc(w);
            }
            kind => kind.enc(w),
        }
        ty.enc(w);
        span.enc(w);
    }

    fn dec(r: &mut Reader) -> Self {
        Expr {
            kind: Codec::dec(r),
            ty: Codec::dec(r),
            span: Codec::dec(r),
        }
    }
}

/// Writes what definitions say, one after the other, into the same room.
pub struct Contents(Writer);

impl Default for Contents {
    fn default() -> Self {
        let mut w = Writer::new();
        w.aside = Some(vec![]);
        Contents(w)
    }
}

impl Contents {
    /// What `def` says: its bytes, and the numbers put aside.
    pub fn of(&mut self, def: &Def) -> (&[u8], &[Aside]) {
        self.write(|w| def.enc(w))
    }

    /// [`Self::of`] what a caller of `def` goes by: a function without its name, place and body;
    /// anything else whole.
    pub fn of_signature(&mut self, def: &Def) -> (&[u8], &[Aside]) {
        self.write(|w| match def {
            Def::Fn(f) => {
                (f.generics, f.is_async, f.is_generator).enc(w);
                f.params.enc(w);
                f.ret.enc(w);
                f.throws.enc(w);
                f.captures.enc(w);
            }
            d => d.enc(w),
        })
    }

    fn write(&mut self, f: impl FnOnce(&mut Writer)) -> (&[u8], &[Aside]) {
        let w = &mut self.0;
        w.out.clear();
        w.aside.get_or_insert_default().clear();
        f(w);
        // Without this a number put aside could be of an AST node, which is written once.
        debug_assert!(w.frags.is_empty(), "a definition holds AST");
        (&w.out, w.aside.as_deref().unwrap_or_default())
    }
}

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
