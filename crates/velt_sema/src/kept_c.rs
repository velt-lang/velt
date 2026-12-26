//! What the driver read of C headers for the program of a kept check, after the check
//! (`KeptCheck::keep_c`).

use crate::hir::{CValue, Def, DefId, Program};

#[derive(Default)]
pub(crate) struct CRead {
    /// The `declare c const` globals with their names and values.
    values: Vec<(DefId, String, CValue)>,
    /// The files these came from, as the driver writes them down.
    inputs: Vec<String>,
}

impl CRead {
    /// The values the driver gave the C constants of `program`, read from `inputs`.
    pub(crate) fn of(program: &Program, inputs: Vec<String>) -> CRead {
        let values = (program.defs.iter().enumerate())
            .filter_map(|(i, d)| match d {
                Def::Global(g) => Some((DefId(i as u32), g.name.clone(), g.c_const?.value?)),
                _ => None,
            })
            .collect();
        CRead { values, inputs }
    }

    pub(crate) fn inputs(&self) -> &[String] {
        &self.inputs
    }

    /// Gives the C constants of a reload's `program` their values.
    pub(crate) fn give(&self, program: &mut Program) {
        for (d, name, value) in &self.values {
            if let Some(Def::Global(g)) = program.defs.get_mut(d.0 as usize) {
                if let Some(c) = g.c_const.as_mut().filter(|_| g.name == *name) {
                    c.value = Some(*value);
                }
            }
        }
    }
}
