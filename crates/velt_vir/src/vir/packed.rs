//! A function whose body is put away small, for a program that is kept but hardly read: what `velt dev`
//! keeps of one it has compiled (a save brings the bodies it changes, and of the others reads few), and
//! one beside the clang processes that compile its text (velt_codegen_llvm's `emit_objects_packing`). As
//! lists in memory the bodies take most of what the process holds, and written down (codec.rs) a small
//! part of that.

use std::borrow::Cow;

use super::{codec, Callee, Const, FuncId, Function, LocalDecl, Operand, Program, Terminator, Ty};

/// The locals, blocks and places of a function, as [`codec`] writes them; empty for one that has them.
#[derive(Clone, Default)]
pub struct Packed {
    bytes: Box<[u8]>,
    /// How many blocks they hold.
    blocks: u32,
    /// Noted of the body before it was put away ([`Function::pack_noting`]).
    calls: Option<Box<CallNotes>>,
}

/// The same body, whether something is noted of it or not.
impl PartialEq for Packed {
    fn eq(&self, other: &Packed) -> bool {
        self.bytes == other.bytes && self.blocks == other.blocks
    }
}

impl Eq for Packed {}

/// What a body tells of the parameters of others: read without taking it out again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CallNotes {
    /// The functions whose address its operands hold, in the order met.
    pub taken: Box<[FuncId]>,
    /// Its direct calls in the order of its blocks.
    pub calls: Box<[(FuncId, ConstArgs)]>,
}

/// A call's arguments that are numbers and flags, by position; empty where none is.
pub type ConstArgs = Box<[Option<(Const, Ty)>]>;

impl CallNotes {
    pub fn of(f: &Function) -> CallNotes {
        let mut taken = vec![];
        crate::notes::each_const(f, &mut |c| {
            if let Const::Func(id) = c {
                taken.push(*id);
            }
        });
        let number = |a: &Operand| match a {
            Operand::Const(c @ (Const::Int(_) | Const::Float(_) | Const::Bool(_)), ty) => {
                Some((c.clone(), *ty))
            }
            _ => None,
        };
        let calls = (f.blocks.iter()).filter_map(|b| match &b.term {
            Terminator::Call {
                callee: Callee::Func(id),
                args,
                ..
            } => {
                let any = args.iter().any(|a| number(a).is_some());
                let args: ConstArgs = match any {
                    true => args.iter().map(number).collect(),
                    false => Box::default(),
                };
                Some((*id, args))
            }
            _ => None,
        });
        CallNotes {
            calls: calls.collect(),
            taken: taken.into(),
        }
    }
}

impl std::fmt::Debug for Packed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.bytes.len())
    }
}

impl Packed {
    /// A copy, of the size it needs: the allocator leaves a block that shrinks as it is unless half of
    /// it is free.
    pub(super) fn of(bytes: &[u8], blocks: usize) -> Packed {
        Packed {
            bytes: bytes.into(),
            blocks: blocks as u32,
            calls: None,
        }
    }

    pub(super) fn noting(self, calls: Option<CallNotes>) -> Packed {
        let calls = calls.map(Box::new);
        Packed { calls, ..self }
    }

    pub(super) fn blocks(&self) -> usize {
        self.blocks as usize
    }

    /// What was noted of the body, if anything.
    pub fn calls(&self) -> Option<&CallNotes> {
        self.calls.as_deref()
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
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

    /// [`Self::pack`], with what the body tells of the functions it calls noted beside it
    /// ([`Packed::calls`]).
    pub fn pack_noting(&mut self) {
        let calls = (!self.blocks.is_empty()).then(|| Box::new(CallNotes::of(self)));
        self.pack();
        self.packed.calls = calls;
    }

    pub(super) fn param_locals(&self) -> Vec<LocalDecl> {
        self.locals[..self.params.len().min(self.locals.len())].to_vec()
    }

    pub fn is_packed(&self) -> bool {
        !self.packed.bytes.is_empty()
    }

    /// The number of its blocks, put away or not.
    pub fn block_count(&self) -> usize {
        match self.is_packed() {
            true => self.packed.blocks as usize,
            false => self.blocks.len(),
        }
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

    /// The function with its body. What is put away is read where it lies, not copied first.
    pub fn whole(&self) -> Cow<'_, Function> {
        match self.is_packed() {
            false => Cow::Borrowed(self),
            true => {
                let (locals, blocks, locs) = codec::decode_body(&self.packed)
                    .expect("ICE: a packed function that can't be read");
                Cow::Owned(Function {
                    symbol: self.symbol.clone(),
                    params: self.params.clone(),
                    locals,
                    blocks,
                    locs,
                    param_attrs: self.param_attrs.clone(),
                    inline_calls: self.inline_calls.clone(),
                    c_abi: self.c_abi.clone(),
                    packed: Packed::default(),
                    ..*self
                })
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
