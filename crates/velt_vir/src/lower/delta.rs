//! What a save changes in the lowered program that runs (kept.rs `KeptLowering::splice`), and how it is put into it.

use super::grown::New;
use crate::vir;

/// What of a program is new since the version before ([`Delta::apply`]), by index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    pub functions: Vec<usize>,
    /// A function or an extern may have another symbol.
    pub symbols: bool,
    pub aggs: Vec<usize>,
    pub statics: Vec<usize>,
}

impl Changed {
    /// `functions` of `program`, and whatever else of it: nothing is known of its tables.
    pub fn functions_of(program: &vir::Program, functions: Vec<usize>) -> Changed {
        Changed {
            functions,
            symbols: true,
            aggs: (0..program.aggs.len()).collect(),
            statics: (0..program.statics.len()).collect(),
        }
    }

    /// With what changed before: two versions' changes in one.
    pub fn and(mut self, before: Changed) -> Changed {
        self.symbols |= before.symbols;
        let all = [
            (&mut self.functions, before.functions),
            (&mut self.aggs, before.aggs),
            (&mut self.statics, before.statics),
        ];
        for (now, before) in all {
            now.extend(before);
            now.sort_unstable();
            now.dedup();
        }
        self
    }
}

/// What a splice changed in the program the kept lowering last gave: the functions it lowered
/// (again or new), by index, and what is new in the program's tables.
pub struct Delta {
    pub funcs: Vec<(u32, vir::Function)>,
    /// The program's function count.
    pub len: usize,
    pub(super) aggs: New<vir::AggLayout>,
    pub externs: Vec<vir::ExternFn>,
    pub(super) statics: New<vir::StaticData>,
    /// All of both, which a debug compiler compares what became of the program's with.
    #[cfg(debug_assertions)]
    pub(super) whole: String,
    pub files: Vec<String>,
    pub debug_types: Vec<vir::DebugTy>,
}

impl Delta {
    /// Make `program` (the last version, its functions possibly optimized since) this version, and say what of it
    /// is new. Refused, and `program` is as it was, where that isn't the last version.
    pub fn apply(self, program: &mut vir::Program) -> Result<Changed, String> {
        if !self.aggs.fits(&program.aggs) || !self.statics.fits(&program.statics) {
            return Err("the program kept has fewer tables than were handed over".into());
        }
        let placeholder = |i: usize| {
            vir::Function::new(
                format!("#{i}"),
                vec![],
                vir::Ty::Unit,
                vir::Linkage::Internal,
            )
        };
        while program.funcs.len() < self.len {
            let i = program.funcs.len();
            program.funcs.push(placeholder(i));
        }
        let functions: Vec<usize> = self.funcs.iter().map(|(i, _)| *i as usize).collect();
        let others = super::super::keys::put_functions(&mut program.funcs, self.funcs);
        // (The optimizer may have added some after them.)
        let mut externs = self.externs.iter().zip(&program.externs);
        let same = self.externs.len() <= program.externs.len()
            && externs.all(|(now, was)| now.symbol == was.symbol);
        let changed = Changed {
            functions,
            symbols: others || !same,
            aggs: self.aggs.put(&mut program.aggs),
            statics: self.statics.put(&mut program.statics),
        };
        #[cfg(debug_assertions)]
        assert!(
            tables(&program.aggs, &program.statics) == self.whole,
            "ICE: what is new in the tables doesn't make them what they are"
        );
        program.externs = self.externs;
        program.files = self.files;
        program.debug_types = self.debug_types;
        Ok(changed)
    }
}

/// The text of both tables.
#[cfg(debug_assertions)]
pub(super) fn tables(aggs: &[vir::AggLayout], statics: &[vir::StaticData]) -> String {
    format!("{aggs:?}{statics:?}")
}
