//! What a caller sees of a function just compiled ([`Finished`]): the form it would be stored in.

use velt_vir::notes::FnNotes;
use velt_vir::tls::TlsCall;
use velt_vir::vir;

use crate::compile::Compiled;
use crate::function::Target;
use crate::kept::{Refs, Stored};

/// A function just compiled, and what it refers to.
pub struct Finished<'a> {
    pub(crate) program: &'a vir::Program,
    pub(crate) target: &'a Target<'a>,
    pub(crate) id: vir::FuncId,
    pub(crate) compiled: &'a Compiled,
    pub(crate) notes: &'a FnNotes,
}

impl Finished<'_> {
    /// Its number in the program.
    pub fn id(&self) -> vir::FuncId {
        self.id
    }

    /// It as it is stored; `Err`: why it can't be.
    pub fn stored(&self, refs: &Refs) -> Result<Stored, String> {
        Stored::of(self.program, refs, self.compiled, self.notes)
    }

    /// Whether `bytes`, the stored form's, make the function again that this is.
    pub fn is(&self, bytes: &[u8], refs: &Refs) -> bool {
        let program = self.program;
        let file = |path: &str| (program.files.iter().position(|f| f == path)).map(|i| i as u32);
        let of = |e: vir::ExternId| TlsCall::of_symbol(&program.ext(e).symbol);
        let again = Stored::from_bytes(bytes)
            .and_then(|s| s.into_compiled(self.id, refs, &|id| self.target.tls(id), &of, &file));
        let Some((again, notes)) = again else {
            return false;
        };
        let same = Stored::of(program, refs, &again, &notes);
        let (a, b) = (&again.code, &self.compiled.code);
        notes == *self.notes
            && again.start == self.compiled.start
            && a.relocs.len() == b.relocs.len()
            && (a.relocs.iter().zip(&b.relocs)).all(|(a, b)| {
                (a.offset, a.kind, a.addend) == (b.offset, b.kind, b.addend)
                    && format!("{:?}", a.name) == format!("{:?}", b.name)
            })
            && same.is_ok_and(|s| s.to_bytes().as_deref() == Some(bytes))
    }
}
