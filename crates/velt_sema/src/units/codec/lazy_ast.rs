//! An AST reference of a definition record that a unit's reader resolves on first use
//! ([`LazyAst`], #2943): a record of std's unit read for its other fields (a class's methods, a
//! function's flags) doesn't decode the declaration it borrows, which was most of its cost.

use std::cell::OnceCell;
use std::marker::PhantomData;
use std::rc::Rc;

use super::ast_refs::AstNode;
use super::{Codec, Frags, Reader, Writer};

/// An `Option<&'m T>` ([`LazyAst::get`]): the node itself, or where a unit's fragment table holds
/// it, resolved when first read. Encoded as the `Option<&T>` it is.
pub(crate) struct LazyAst<'m, T: 'static> {
    /// The node once resolved (a pointer, so that a record stays covariant in `'m`).
    node: OnceCell<Option<*const T>>,
    life: PhantomData<&'m T>,
    /// The fragment table and the node's number in it, while not resolved.
    at: Option<(Rc<Frags>, u32)>,
}

impl<'m, T: AstNode> LazyAst<'m, T> {
    /// `node`, resolved.
    pub(crate) fn ready(node: Option<&'m T>) -> Self {
        let cell = OnceCell::new();
        _ = cell.set(node.map(|n| n as *const T));
        LazyAst {
            node: cell,
            life: PhantomData,
            at: None,
        }
    }

    /// The node, resolved from the unit's fragment table on the first read.
    pub(crate) fn get(&self) -> Option<&'m T> {
        let p = self.node.get_or_init(|| {
            let (frags, i) = self.at.as_ref()?;
            Some(match frags.node::<T>(*i as usize) {
                Some(p) => p,
                // A damaged fragment (the unit's checks let it through): a placeholder, as
                // `&T`'s decoder gives.
                None => Box::leak(Box::new(T::placeholder())) as *const T,
            })
        });
        // SAFETY: a node borrowed for `'m` ([`LazyAst::ready`]) or one of the fragment table's
        // arena, which outlives every value decoded with it (`Arena`'s contract, which the unit
        // reader's caller keeps).
        p.map(|p| unsafe { &*p })
    }

    pub(crate) fn is_some(&self) -> bool {
        self.at.is_some() || self.get().is_some()
    }
}

impl<T: AstNode> Default for LazyAst<'_, T> {
    fn default() -> Self {
        LazyAst::ready(None)
    }
}

impl<T: AstNode> Clone for LazyAst<'_, T> {
    fn clone(&self) -> Self {
        LazyAst {
            node: self.node.clone(),
            life: PhantomData,
            at: self.at.clone(),
        }
    }
}

impl<T: AstNode + std::fmt::Debug> std::fmt::Debug for LazyAst<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.get().fmt(f)
    }
}

impl<T: AstNode> Codec for LazyAst<'_, T> {
    fn enc(&self, w: &mut Writer) {
        self.get().enc(w)
    }

    fn dec(r: &mut Reader) -> Self {
        let Some(frags) = r.frags.clone() else {
            return LazyAst::ready(Option::<&T>::dec(r));
        };
        match r.byte() {
            0 => LazyAst::ready(None),
            1 => LazyAst {
                node: OnceCell::new(),
                life: PhantomData,
                at: Some((frags, r.uint() as u32)),
            },
            _ => {
                r.fail();
                LazyAst::ready(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Arena;
    use super::*;
    use velt_syntax::ast;

    /// A class declaration read back through a unit's fragment table: resolved when first read,
    /// not when its record is decoded.
    #[test]
    fn a_lazy_reference_comes_back_as_it_was_written() {
        let (m, _) = velt_syntax::parse_file(velt_common::FileId(0), "class C { x = 1; }\n");
        let ast::ItemKind::Class(decl) = &m.items[0].kind else {
            panic!("a class");
        };
        let mut w = Writer::new();
        LazyAst::ready(Some(decl)).enc(&mut w);
        LazyAst::<ast::TypeDecl>::ready(None).enc(&mut w);
        let (bytes, files) = w.finish();
        let arena = Arena::default();
        // SAFETY: what is decoded is dropped in this function, before `arena`.
        let mut r = unsafe { Reader::with_arena(&bytes, &files, &arena) };
        let (some, none) = (
            LazyAst::<ast::TypeDecl>::dec(&mut r),
            LazyAst::<ast::TypeDecl>::dec(&mut r),
        );
        assert!(r.done());
        assert!(
            some.at.is_some() && some.node.get().is_none(),
            "resolved before it is read"
        );
        assert_eq!(
            some.get().map(|d| d.name.name.clone()),
            Some("C".to_string())
        );
        assert!(none.get().is_none() && !none.is_some());
    }
}
