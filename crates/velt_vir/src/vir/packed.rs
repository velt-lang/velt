//! A function whose body is put away small, for a program that is kept but hardly read: beside the clang
//! processes that compile its text (velt_codegen_llvm's `emit_objects_packing`). As lists in memory the
//! bodies take most of what the process holds, and written down (codec.rs) a small part of that.

use std::borrow::Cow;

use super::{codec, Function};

/// The locals, blocks and places of a function, as [`codec`] writes them; empty for one that has them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Packed(Box<[u8]>);

impl std::fmt::Debug for Packed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

impl Packed {
    /// A block of just their size: `into_boxed_slice` would keep the room `bytes` grew, which the
    /// allocator (mimalloc) doesn't take back while more than half of it is used.
    pub(super) fn of(bytes: &[u8]) -> Packed {
        Packed(bytes.into())
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Function {
    /// Puts the body away. Until [`Self::unpack`] the function reads as one without blocks: declared,
    /// not defined, which no code can be made of. Its parameters' locals stay: the code of its callers
    /// goes by their names (`slots::has_out_pointer`).
    pub fn pack(&mut self) {
        if !self.blocks.is_empty() {
            self.packed = codec::encode_body(self);
            let params = self.params.len().min(self.locals.len());
            let params = self.locals.drain(..params).collect();
            (self.locals, self.blocks, self.locs) = (params, vec![], vec![]);
        }
    }

    pub fn is_packed(&self) -> bool {
        !self.packed.0.is_empty()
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
