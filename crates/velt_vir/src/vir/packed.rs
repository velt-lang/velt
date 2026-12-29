//! A function whose body is put away small, for a program that is kept but hardly read: what `velt dev`
//! keeps of one it has compiled (a save brings the bodies it changes, and of the others reads few), and
//! one beside the clang processes that compile its text (velt_codegen_llvm's `emit_objects_packing`). As
//! lists in memory the bodies take most of what the process holds, and written down (codec.rs) a small
//! part of that.

use std::borrow::Cow;

use super::{codec, Function, LocalDecl, Program};

/// The locals, blocks and places of a function, as [`codec`] writes them; empty for one that has them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Packed(Box<[u8]>);

impl std::fmt::Debug for Packed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

impl Packed {
    /// A copy, of the size it needs: the allocator leaves a block that shrinks as it is unless half of
    /// it is free.
    pub(super) fn of(bytes: &[u8]) -> Packed {
        Packed(bytes.into())
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl Function {
    /// Puts the body away. Until [`Self::unpack`] the function reads as one without blocks: declared,
    /// not defined, which no code can be made of. Its parameters' locals stay, as the code of its
    /// callers reads them ([`crate::slots::has_out_pointer`]).
    pub fn pack(&mut self) {
        if !self.blocks.is_empty() {
            self.packed = codec::encode_body(self);
            (self.locals, self.blocks, self.locs) = (self.param_locals(), vec![], vec![]);
        }
    }

    fn param_locals(&self) -> Vec<LocalDecl> {
        self.locals[..self.params.len().min(self.locals.len())].to_vec()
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
                codec::encode_body(self) == packed,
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
        self.unpack_those(|_| true);
    }

    /// Takes out the bodies of the functions `of` says yes to.
    pub fn unpack_those(&mut self, of: impl Fn(&Function) -> bool + Sync) {
        let mut packed: Vec<&mut Function> =
            self.funcs.iter_mut().filter(|f| f.is_packed()).collect();
        crate::parallel::each_mut(&mut packed, |f| {
            if of(f) {
                f.unpack();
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
