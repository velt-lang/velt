//! The entries of a definition table put away: a kept check's, which hold what a large program takes
//! 50 MB for and of which a save reads a few hundred ([`DefTable::written_out`]). Written out they take a
//! sixth of it, and one is read back on its first use.
//!
//! [`DefTable::written_out`]: crate::ctx::DefTable::written_out

use velt_common::FileId;

use super::{Codec, Reader, Writer, DECODE_STACK};

/// An entry of fewer bytes than this always reads back: a level it is nested takes three bytes at least,
/// so it has fewer than 700, for which half of a reader's stack is enough (the test below).
const SHORT: usize = 2000;

/// Entries written one after another, each read back by itself.
pub(crate) struct Away {
    bytes: Box<[u8]>,
    /// Where each entry ends in `bytes`; one that ends where it starts isn't here.
    ends: Box<[u32]>,
    files: Box<[FileId]>,
}

impl Away {
    /// The `n` entries `get` has, but for those that don't read back: one nested deeper than a reader goes,
    /// or more than fit.
    pub(crate) fn of<'a, T: Codec + 'a>(n: usize, get: impl Fn(usize) -> Option<&'a T>) -> Away {
        let mut w = Writer::new();
        let mut ends = Vec::with_capacity(n);
        for i in 0..n {
            let start = w.out.len();
            if let Some(x) = get(i) {
                x.enc(&mut w);
                let bytes = &w.out[start..];
                // (A debug compiler reads each, and compares.)
                let reads = bytes.len() < SHORT && !cfg!(debug_assertions)
                    || read::<T>(bytes, &w.file_list).is_some_and(|back| {
                        debug_assert!(
                            super::content_of(&back) == super::content_of(x),
                            "ICE: entry {i} is another one when it is read back"
                        );
                        true
                    });
                if !reads || u32::try_from(w.out.len()).is_err() {
                    w.out.truncate(start);
                }
            }
            ends.push(w.out.len() as u32);
        }
        Away {
            bytes: w.out.into(),
            ends: ends.into(),
            files: w.file_list.into(),
        }
    }

    fn range(&self, i: usize) -> std::ops::Range<usize> {
        let start = i.checked_sub(1).map_or(0, |i| self.ends[i]);
        start as usize..self.ends[i] as usize
    }

    /// Is entry `i` here?
    pub(crate) fn has(&self, i: usize) -> bool {
        !self.range(i).is_empty()
    }

    /// Entry `i`, which is here.
    pub(crate) fn read<T: Codec>(&self, i: usize) -> T {
        read(&self.bytes[self.range(i)], &self.files).expect("ICE: an entry put away is damaged")
    }
}

/// The value `bytes` are of, unless it is nested deeper than [`DECODE_STACK`] allows: the same for every
/// thread, so that what was read once is read again.
fn read<T: Codec>(bytes: &[u8], files: &[FileId]) -> Option<T> {
    let mut r = Reader {
        stack_floor: crate::stack_address().saturating_sub(DECODE_STACK),
        ..Reader::bare(bytes, files)
    };
    let x = T::dec(&mut r);
    r.done().then_some(x)
}

#[cfg(test)]
mod tests {
    use velt_common::Span;

    use super::*;
    use crate::hir::{Block, Expr, ExprKind, Lit, Stmt, StmtKind, TyId};

    fn expr(kind: ExprKind) -> Expr {
        let (ty, span) = (TyId(0), Span::new(FileId(0), 0, 0));
        Expr { kind, ty, span }
    }

    fn in_cast(e: Expr) -> ExprKind {
        ExprKind::Cast(Box::new(e))
    }

    fn in_block(e: Expr) -> ExprKind {
        let span = e.span;
        let kind = StmtKind::Expr(e);
        ExprKind::Block(Block {
            stmts: vec![Stmt { kind, span }],
            value: None,
            span,
        })
    }

    /// What is nested as deep as [`SHORT`] bytes allow reads back with half of the stack, with the smallest
    /// levels there are and those that take a reader through the most functions.
    #[test]
    fn a_short_entry_is_never_nested_too_deep() {
        for level in [in_cast as fn(Expr) -> ExprKind, in_block] {
            let mut e = expr(ExprKind::Lit(Lit::Int(velt_common::U128::new(1))));
            let mut levels = 0;
            loop {
                let next = expr(level(e.clone()));
                let mut w = Writer::new();
                next.enc(&mut w);
                if w.out.len() >= SHORT {
                    break;
                }
                (e, levels) = (next, levels + 1);
            }
            let mut w = Writer::new();
            e.enc(&mut w);
            let mut r = Reader {
                stack_floor: crate::stack_address().saturating_sub(DECODE_STACK / 2),
                ..Reader::bare(&w.out, &w.file_list)
            };
            Expr::dec(&mut r);
            assert!(r.done() && levels > 100, "{levels} levels");
        }
    }
}
