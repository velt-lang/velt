//! A function record's source ([`FnSource`]) that a unit's reader resolves on first use
//! ([`LazySource`], #2943), as [`super::lazy_ast::LazyAst`] does for a declaration: a std
//! function's record read for its flags or its signature doesn't decode its declaration.

use std::cell::OnceCell;
use std::marker::PhantomData;
use std::rc::Rc;

use velt_syntax::ast;

use super::ast_refs::AstNode;
use super::{Codec, Frags, Reader, Writer};
use crate::defs::FnSource;

/// A resolved [`FnSource`], by pointers (so that a record stays covariant in `'m`).
#[derive(Clone, Copy)]
enum Raw {
    Decl(*const ast::FnDecl),
    Default(*const ast::FnSig, *const ast::Block),
}

/// An `Option<FnSource<'m>>` ([`LazySource::get`]): the source itself, or the numbers of its
/// nodes in a unit's fragment table, resolved when first read.
pub(crate) struct LazySource<'m> {
    raw: OnceCell<Option<Raw>>,
    life: PhantomData<FnSource<'m>>,
    /// The fragment table and the nodes' numbers (one for a declaration, two for a default
    /// method's signature and body), while not resolved.
    at: Option<(Rc<Frags>, u32, Option<u32>)>,
}

impl<'m> LazySource<'m> {
    /// `source`, resolved.
    pub(crate) fn ready(source: Option<FnSource<'m>>) -> Self {
        let raw = OnceCell::new();
        _ = raw.set(source.map(|s| match s {
            FnSource::Decl(d) => Raw::Decl(d),
            FnSource::Default(s, b) => Raw::Default(s, b),
        }));
        LazySource {
            raw,
            life: PhantomData,
            at: None,
        }
    }

    /// The source, resolved from the unit's fragment table on the first read.
    pub(crate) fn get(&self) -> Option<FnSource<'m>> {
        let raw = self.raw.get_or_init(|| {
            let (frags, i, j) = self.at.as_ref()?;
            Some(match j {
                None => Raw::Decl(node::<ast::FnDecl>(frags, *i)),
                Some(j) => Raw::Default(node(frags, *i), node(frags, *j)),
            })
        });
        // SAFETY: nodes borrowed for `'m` ([`LazySource::ready`]) or of the fragment table's
        // arena, which outlives every value decoded with it (`Arena`'s contract, which the unit
        // reader's caller keeps).
        raw.map(|r| unsafe {
            match r {
                Raw::Decl(d) => FnSource::Decl(&*d),
                Raw::Default(s, b) => FnSource::Default(&*s, &*b),
            }
        })
    }

    /// Is there a source, told without resolving it.
    pub(crate) fn is_some(&self) -> bool {
        self.at.is_some() || self.get().is_some()
    }
}

/// Node `i` of `frags`: a placeholder for a damaged one, as `&T`'s decoder gives.
fn node<T: AstNode>(frags: &Frags, i: u32) -> *const T {
    frags
        .node::<T>(i as usize)
        .unwrap_or_else(|| Box::leak(Box::new(T::placeholder())) as *const T)
}

impl Default for LazySource<'_> {
    fn default() -> Self {
        LazySource::ready(None)
    }
}

impl Clone for LazySource<'_> {
    fn clone(&self) -> Self {
        LazySource {
            raw: self.raw.clone(),
            life: PhantomData,
            at: self.at.clone(),
        }
    }
}

impl std::fmt::Debug for LazySource<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.get().fmt(f)
    }
}

/// `0`: none; `1` and a node: a declaration; `2` and two nodes: a default method's signature and
/// body.
impl Codec for LazySource<'_> {
    fn enc(&self, w: &mut Writer) {
        match self.get() {
            None => w.byte(0),
            Some(FnSource::Decl(d)) => {
                w.byte(1);
                d.enc(w);
            }
            Some(FnSource::Default(s, b)) => {
                w.byte(2);
                s.enc(w);
                b.enc(w);
            }
        }
    }

    fn dec(r: &mut Reader) -> Self {
        let tag = r.byte();
        let Some(frags) = r.frags.clone() else {
            return LazySource::ready(match tag {
                0 => None,
                1 => Some(FnSource::Decl(Codec::dec(r))),
                2 => Some(FnSource::Default(Codec::dec(r), Codec::dec(r))),
                _ => {
                    r.fail();
                    None
                }
            });
        };
        let at = match tag {
            0 => return LazySource::ready(None),
            1 => (frags, r.uint() as u32, None),
            2 => {
                let i = r.uint() as u32;
                (frags, i, Some(r.uint() as u32))
            }
            _ => {
                r.fail();
                return LazySource::ready(None);
            }
        };
        LazySource {
            raw: OnceCell::new(),
            life: PhantomData,
            at: Some(at),
        }
    }
}
