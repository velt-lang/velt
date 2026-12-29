//! A function whose body is put away small, for a program that is kept but hardly read: beside the clang
//! processes that compile its text (velt_codegen_llvm's `emit_objects_packing`). As lists in memory the
//! bodies take most of what the process holds, and written down (codec.rs) a small part of that.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use super::{codec, Function};

/// The locals, blocks and places of a function, as [`codec`] writes them, in a block it may share with
/// other functions; empty for one that has them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Packed {
    block: Option<Arc<[u8]>>,
    at: Range<usize>,
}

impl std::fmt::Debug for Packed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.bytes().len())
    }
}

impl Packed {
    pub(super) fn bytes(&self) -> &[u8] {
        let block = self.block.as_deref().unwrap_or_default();
        &block[self.at.clone()]
    }
}

/// Puts functions away several at a time, in one block. A block for each would be as small as the lists
/// they free, and take their place in the allocator's pages: those would never become empty.
#[derive(Default)]
pub struct Packer {
    bytes: Vec<u8>,
    /// The functions written, with where they begin.
    of: Vec<(usize, usize)>,
}

impl Packer {
    /// Writes the body of function `i`. It stays as it is until [`Self::finish`], and must not change
    /// before.
    pub fn add(&mut self, i: usize, func: &Function) {
        if !func.blocks.is_empty() {
            self.of.push((i, self.bytes.len()));
            codec::encode_body(func, &mut self.bytes);
        }
    }

    /// How many bytes it has written.
    pub fn size(&self) -> usize {
        self.bytes.len()
    }

    /// Puts the functions it was given away, which are `funcs` by their number.
    pub fn finish(&mut self, funcs: &mut [Function]) {
        let block: Arc<[u8]> = self.bytes.as_slice().into();
        let mut end = block.len();
        for (i, start) in self.of.drain(..).rev() {
            let packed = Packed {
                block: Some(block.clone()),
                at: start..end,
            };
            funcs[i].put_away(packed);
            end = start;
        }
        self.bytes.clear();
    }
}

impl Function {
    /// Puts the body away. Until [`Self::unpack`] the function reads as one without blocks: declared,
    /// not defined, which no code can be made of. Its parameters' locals stay: the code of its callers
    /// goes by their names (`slots::has_out_pointer`). Several at once: [`Packer`].
    pub fn pack(&mut self) {
        let mut packer = Packer::default();
        packer.add(0, self);
        packer.finish(std::slice::from_mut(self));
    }

    fn put_away(&mut self, packed: Packed) {
        self.packed = packed;
        let params = self.params.len().min(self.locals.len());
        let params = self.locals.drain(..params).collect();
        (self.locals, self.blocks, self.locs) = (params, vec![], vec![]);
    }

    pub fn is_packed(&self) -> bool {
        self.packed.block.is_some()
    }

    /// Whether the program defines it: one without blocks is declared, unless they are put away.
    pub fn has_body(&self) -> bool {
        !self.blocks.is_empty() || self.is_packed()
    }

    /// Takes the body out again, if it was put away.
    pub fn unpack(&mut self) {
        if self.is_packed() {
            let packed = std::mem::take(&mut self.packed);
            (self.locals, self.blocks, self.locs) =
                codec::decode_body(&packed).expect("ICE: a packed function that can't be read");
        }
    }

    /// The function with its body.
    pub fn whole(&self) -> Cow<'_, Function> {
        match self.is_packed() {
            false => Cow::Borrowed(self),
            true => {
                let mut f = self.clone();
                f.unpack();
                Cow::Owned(f)
            }
        }
    }
}
