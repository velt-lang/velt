//! Std function bodies kept encoded until the check reaches them (#5249). A program loads far
//! more std than its live code reaches (lazy std, docs/internals/design/lazy-std.md, leaves the
//! rest unchecked), and the parsed bodies of the unreached functions were a large part of the
//! check's peak memory. The loader hands sema such a body in the compact form of the AST cache
//! ([`velt_syntax::encode_fragment`]) and the function's AST with an empty body of the same
//! span; the body check decodes it the first time it checks the function ([`LazyBody::block`]):
//! the same nodes, spans and node ids as the parse.
//!
//! Only bodies that nothing before the body check reads are kept so ([`keep_lazy`]): the
//! passes that walk bodies earlier (nested items, the lifting of local generic and named
//! arrows, return inference, the loader's JSX and (a1) checks) find nothing in them, so an
//! empty body tells them what the whole one would.

use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use velt_common::FileId;
use velt_syntax::ast;
use velt_syntax::visit::{walk_block, Visit};

/// One kept body: where it starts and its encoding (a range of `all`), decoded when it is asked for.
pub struct LazyBody {
    lo: u32,
    all: Arc<Vec<u8>>,
    at: Range<usize>,
    /// The decoded body, as long as somebody holds it.
    block: Mutex<Weak<ast::Block>>,
}

/// A module's kept bodies, by where they start. A copy (the source rewrites rebuild modules)
/// shares them.
#[derive(Clone, Default)]
pub struct LazyBodies {
    bodies: Arc<Vec<LazyBody>>,
}

impl LazyBodies {
    /// The kept body that starts at byte `lo`, if any.
    pub fn at(&self, lo: u32) -> Option<&LazyBody> {
        let i = self.bodies.binary_search_by_key(&lo, |b| b.lo).ok()?;
        Some(&self.bodies[i])
    }

    /// How many bodies are kept.
    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    /// How many of them are decoded now: somebody holds them.
    pub fn decoded(&self) -> usize {
        let held = |b: &&LazyBody| {
            let block = b.block.lock().unwrap_or_else(PoisonError::into_inner);
            block.strong_count() > 0
        };
        self.bodies.iter().filter(held).count()
    }

    /// No body is kept.
    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// The bodies as bytes, for a cache that keeps them with their module's encoding
    /// ([`LazyBodies::from_bytes`]): how many, where each starts and how long its encoding is,
    /// then the encodings.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = (self.bodies.len() as u32).to_le_bytes().to_vec();
        for b in self.bodies.iter() {
            out.extend_from_slice(&b.lo.to_le_bytes());
            out.extend_from_slice(&(b.at.len() as u32).to_le_bytes());
        }
        for b in self.bodies.iter() {
            out.extend_from_slice(&b.all[b.at.clone()]);
        }
        out
    }

    /// The bodies [`LazyBodies::to_bytes`] wrote at the start of `bytes`, and how many bytes they
    /// take there; `None` when `bytes` is cut short.
    pub fn from_bytes(bytes: Vec<u8>) -> Option<(LazyBodies, Arc<Vec<u8>>, usize)> {
        let word = |i: usize| {
            let b = bytes.get(i * 4..i * 4 + 4)?;
            Some(u32::from_le_bytes(b.try_into().ok()?))
        };
        let n = word(0)? as usize;
        let mut end = n.checked_mul(8)?.checked_add(4)?;
        let mut found = vec![];
        for i in 0..n {
            let (lo, len) = (word(1 + 2 * i)?, word(2 + 2 * i)? as usize);
            let at = end..end.checked_add(len)?;
            end = at.end;
            found.push((lo, at));
        }
        if end > bytes.len() {
            return None;
        }
        let all = Arc::new(bytes);
        let bodies = (found.into_iter())
            .map(|(lo, at)| LazyBody {
                lo,
                all: all.clone(),
                at,
                block: Mutex::default(),
            })
            .collect();
        let bodies = LazyBodies {
            bodies: Arc::new(bodies),
        };
        Some((bodies, all, end))
    }

    /// Puts each kept body back in its function in `module` (of file `file`), whole.
    pub fn put_back(&self, module: &mut ast::Module, file: FileId) {
        for item in &mut module.items {
            let ast::ItemKind::Function(f) = &mut item.kind else {
                continue;
            };
            if let Some(b) = self.at(f.body.span.lo) {
                let body: ast::Block =
                    velt_syntax::decode_fragment(&b.all[b.at.clone()], file, &[])
                        .expect("ICE: a std function body kept encoded does not decode");
                f.body = body.into();
            }
        }
    }
}

impl LazyBody {
    /// The body, decoded unless somebody holds it still (with its spans in `file`). The check of the
    /// function holds it, for all that ask meanwhile; afterwards it goes: a program's check would
    /// otherwise hold the trees of all std code it reaches to its end, and `velt dev` for good.
    ///
    /// Decoded right here, on the checking thread's stack (sema's, `SEMA_STACK_BYTES`, as the
    /// units' fragments are): the check recurses over the body on this stack next, deeper per
    /// level than the decoder, and a thread of the parser's own for each body (what a decode
    /// does elsewhere) cost a program's check more wall time than the decoding.
    pub fn block(&self, file: FileId) -> Arc<ast::Block> {
        let mut held = self.block.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(block) = held.upgrade() {
            return block;
        }
        let block = velt_syntax::with_stack_of(crate::SEMA_STACK_BYTES, || {
            velt_syntax::decode_fragment::<ast::Block>(&self.all[self.at.clone()], file, &[])
        });
        let block = Arc::new(block.expect("ICE: a std function body kept encoded does not decode"));
        *held = Arc::downgrade(&block);
        block
    }
}

/// Keeps the eligible free function bodies of std module `module` (parsed from `file`)
/// encoded, leaving each an empty block of its span in the AST. A body is eligible when its
/// function has a written result type, is neither async nor a generator, and the body declares
/// no item, has no JSX, no generic arrow and no arrow or function
/// expression stored in a local of its own: what the passes before the body check look for.
pub fn keep_lazy(module: &mut ast::Module, file: FileId) -> LazyBodies {
    let mut bodies = vec![];
    for item in &mut module.items {
        let ast::ItemKind::Function(f) = &mut item.kind else {
            continue;
        };
        if !eligible(f) {
            continue;
        }
        let bytes = velt_syntax::encode_fragment::<ast::Block>(&f.body, file, &mut |other| other.0);
        let span = f.body.span;
        f.body = ast::Block {
            stmts: Vec::new(),
            span,
        }
        .into();
        bodies.push(LazyBody {
            lo: span.lo,
            at: 0..bytes.len(),
            all: Arc::new(bytes),
            block: Mutex::default(),
        });
    }
    bodies.sort_by_key(|b| b.lo);
    LazyBodies {
        bodies: Arc::new(bodies),
    }
}

/// May `f`'s body be kept encoded ([`keep_lazy`])?
fn eligible(f: &ast::FnDecl) -> bool {
    let sig = &f.sig;
    if f.body.stmts.is_empty() || sig.ret.is_none() || sig.is_async || sig.generator.is_some() {
        return false;
    }
    let mut scan = Scan { found: false };
    walk_block(&f.body, &mut scan);
    !scan.found
}

/// Looks for what a pass before the body check reads in a body.
struct Scan {
    found: bool,
}

impl<'a> Visit<'a> for Scan {
    fn item(&mut self, _item: &'a ast::Item) {
        self.found = true;
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        let named_fn = v.init.as_ref().is_some_and(|e| {
            matches!(
                e.kind,
                ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_)
            )
        });
        if named_fn {
            self.found = true;
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Jsx(_) => self.found = true,
            ast::ExprKind::Arrow { type_params, .. } if !type_params.is_empty() => {
                self.found = true
            }
            _ => {}
        }
    }
}
