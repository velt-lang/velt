//! The AST fragments of an encoding, each decoded once.

use std::rc::Rc;

use velt_common::FileId;

use super::ast_refs::AstNode;
use super::{Arena, Reader};
use crate::units::disk::bytes::Bytes;

/// The AST fragments of an encoding ([`Writer::finish`]), each decoded into an [`Arena`] when a
/// value first refers to it.
pub(crate) struct Frags {
    bytes: Rc<Bytes>,
    /// Where the fragments' bytes start in `bytes`.
    base: usize,
    starts: Vec<u32>,
    files: Rc<Vec<FileId>>,
    /// Where decoded nodes live (`Arena`'s contract: it outlives everything decoded).
    pub(super) arena: Option<*const Arena>,
    /// Where what follows the fragments starts in `bytes`.
    pub(super) end: usize,
    /// Each fragment decoded so far, with its type.
    nodes: std::cell::RefCell<Vec<Option<(std::any::TypeId, *const ())>>>,
}

impl Frags {
    /// The fragment table at `pos` in `bytes`; `None` when it is damaged.
    pub(super) fn read(
        bytes: &Rc<Bytes>,
        pos: usize,
        files: Rc<Vec<FileId>>,
        arena: Option<*const Arena>,
    ) -> Option<Frags> {
        let mut r = Reader::bare(&bytes[..], &[]);
        r.pos = pos;
        r.header();
        let n = r.len();
        let starts: Vec<u32> = (0..n).map(|_| r.u32()).collect();
        let size = r.len();
        let base = r.pos;
        r.take(size);
        if r.failed {
            return None;
        }
        Some(Frags {
            bytes: bytes.clone(),
            base,
            end: r.pos,
            nodes: std::cell::RefCell::new(vec![None; starts.len()]),
            starts,
            files,
            arena,
        })
    }

    /// Fragment `i` as a `T`, decoded into the arena if it wasn't; `None` when there is no such
    /// fragment, it is of another type or doesn't decode, or there is no arena.
    pub(crate) fn node<T: AstNode>(&self, i: usize) -> Option<*const T> {
        let id = std::any::TypeId::of::<T>();
        if let Some(&Some((t, p))) = self.nodes.borrow().get(i) {
            return (t == id).then_some(p.cast());
        }
        let arena = self.arena?;
        let start = self.base + *self.starts.get(i)? as usize;
        let mut r = Reader::bare(&self.bytes[..], &self.files);
        r.pos = start;
        let file = r.file();
        let n = r.len();
        let mut bytes = Vec::with_capacity(velt_syntax::AST_FORMAT.len() + n);
        bytes.extend_from_slice(velt_syntax::AST_FORMAT);
        bytes.extend_from_slice(r.take(n));
        if r.failed {
            return None;
        }
        // On sema's thread, whose stack is sema's (`SEMA_STACK_BYTES`): the fragment decodes
        // right here, not on a parser thread of its own.
        let node = velt_syntax::with_stack_of(crate::SEMA_STACK_BYTES, || {
            velt_syntax::decode_fragment::<T>(&bytes, file, &self.files)
        })?;
        // SAFETY: the arena outlives everything decoded with it (`Arena`'s contract).
        let p = unsafe { (*arena).keep(node) };
        self.nodes.borrow_mut()[i] = Some((id, p.cast()));
        Some(p)
    }
}
