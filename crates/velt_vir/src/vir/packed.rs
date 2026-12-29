//! A function whose body is put away small, for a program that is kept but hardly read: what `velt dev`
//! keeps of one it has compiled (a save brings the bodies it changes, and of the others reads few), and
//! one beside the clang processes that compile its text (velt_codegen_llvm's `emit_objects_packing`). As
//! lists in memory the bodies take most of what the process holds, and written down (codec.rs) a small
//! part of that.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use super::{codec, Function, LocalDecl, Program};

/// The locals, blocks and places of a function, as [`codec`] writes them, in a block it may share with
/// other functions; empty for one that has them.
#[derive(Clone, Default)]
pub struct Packed {
    block: Option<Arc<[u8]>>,
    at: Range<usize>,
}

impl PartialEq for Packed {
    fn eq(&self, other: &Packed) -> bool {
        self.bytes() == other.bytes()
    }
}

impl Eq for Packed {}

impl std::fmt::Debug for Packed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.bytes().len())
    }
}

impl Packed {
    pub fn bytes(&self) -> &[u8] {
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
    /// not defined, which no code can be made of. Its parameters' locals stay, as the code of its
    /// callers reads them ([`crate::slots::has_out_pointer`]). Several at once: [`Packer`].
    pub fn pack(&mut self) {
        let mut packer = Packer {
            bytes: Vec::with_capacity(codec::FUNCTION),
            of: vec![],
        };
        packer.add(0, self);
        packer.finish(std::slice::from_mut(self));
    }

    fn put_away(&mut self, packed: Packed) {
        self.packed = packed;
        (self.locals, self.blocks, self.locs) = (self.param_locals(), vec![], vec![]);
    }

    fn is_written_as(&self, packed: &Packed) -> bool {
        let mut bytes = vec![];
        codec::encode_body(self, &mut bytes);
        bytes == packed.bytes()
    }

    fn param_locals(&self) -> Vec<LocalDecl> {
        self.locals[..self.params.len().min(self.locals.len())].to_vec()
    }

    pub fn is_packed(&self) -> bool {
        self.packed.block.is_some()
    }

    /// Takes the body out again, if it was put away.
    pub fn unpack(&mut self) {
        if self.is_packed() {
            let packed = std::mem::take(&mut self.packed);
            (self.locals, self.blocks, self.locs) =
                codec::decode_body(&packed).expect("ICE: a packed function that can't be read");
        }
    }

    /// `work` over the function with its body, which is put away again if it was.
    pub fn with_body<R>(&mut self, work: impl FnOnce(&mut Function) -> R) -> R {
        let was = self.is_packed();
        self.unpack();
        let out = work(self);
        if was {
            self.pack();
        }
        out
    }

    /// [`Self::with_body`] of a `work` that says whether it changed the function: a body it only read
    /// isn't written down again.
    pub fn with_body_read(&mut self, work: impl FnOnce(&mut Function) -> bool) -> bool {
        if !self.is_packed() {
            return work(self);
        }
        let packed = std::mem::take(&mut self.packed);
        (self.locals, self.blocks, self.locs) =
            codec::decode_body(&packed).expect("ICE: a packed function that can't be read");
        let changed = work(self);
        if changed {
            self.pack();
        } else {
            debug_assert!(
                self.is_written_as(&packed),
                "ICE: `{}` was changed after all",
                self.symbol
            );
            (self.locals, self.blocks, self.locs) = (self.param_locals(), vec![], vec![]);
            self.packed = packed;
        }
        changed
    }

    /// Whether the program defines it: one without blocks is declared, unless they are put away.
    pub fn has_body(&self) -> bool {
        !self.blocks.is_empty() || self.is_packed()
    }

    /// The function with its body; what is left has none, put away or not.
    pub fn take_body(&mut self) -> Function {
        let packed = std::mem::take(&mut self.packed);
        let body = (
            std::mem::take(&mut self.locals),
            std::mem::take(&mut self.blocks),
            std::mem::take(&mut self.locs),
        );
        let mut whole = self.clone();
        whole.packed = packed;
        (whole.locals, whole.blocks, whole.locs) = body;
        whole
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

impl Program {
    /// Leaves out where in the source its code is from.
    pub fn clear_places(&mut self) {
        self.files.clear();
        (self.funcs.iter_mut()).for_each(|f| f.with_body(|f| f.locs.clear()));
    }

    pub fn unpack(&mut self) {
        self.funcs.iter_mut().for_each(Function::unpack);
    }

    /// The program with every body.
    pub fn whole(&self) -> Cow<'_, Program> {
        match self.funcs.iter().any(Function::is_packed) {
            false => Cow::Borrowed(self),
            true => {
                let mut p = self.clone();
                p.unpack();
                Cow::Owned(p)
            }
        }
    }
}
