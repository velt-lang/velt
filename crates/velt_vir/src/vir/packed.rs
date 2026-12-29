//! A function whose body is put away small: what `velt dev` keeps of a program it has compiled. A save
//! brings the bodies it changes, and of the others reads few; as lists in memory they take most of what
//! the process keeps, and written down (codec.rs) a small part of that.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use super::{codec, Function, LocalDecl, Program};
use crate::parallel::{jobs, map_chunks};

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
    /// not defined, which no code can be made of. Its parameters' locals stay, as the code of its
    /// callers reads them ([`crate::slots::has_out_pointer`]). Several at once: [`Packer`].
    pub fn pack(&mut self) {
        let mut packer = Packer::default();
        packer.add(0, self);
        packer.finish(std::slice::from_mut(self));
    }

    fn put_away(&mut self, packed: Packed) {
        self.packed = packed;
        (self.locals, self.blocks, self.locs) = (self.param_locals(), vec![], vec![]);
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

/// How many functions a thread takes out at a time.
const UNPACK_AT_ONCE: usize = 64;

impl Program {
    /// Leaves out where in the source its code is from.
    pub fn clear_places(&mut self) {
        self.files.clear();
        (self.funcs.iter_mut()).for_each(|f| f.with_body(|f| f.locs.clear()));
    }

    /// Takes every body out again, on every core.
    pub fn unpack(&mut self) {
        if !self.funcs.iter().any(Function::is_packed) {
            return;
        }
        let parts: Vec<_> = self
            .funcs
            .chunks_mut(UNPACK_AT_ONCE)
            .map(Mutex::new)
            .collect();
        map_chunks(&parts, 1, 2, jobs(), |_, parts| {
            for part in parts {
                let mut part = part.lock().unwrap_or_else(PoisonError::into_inner);
                part.iter_mut().for_each(Function::unpack);
            }
        });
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
