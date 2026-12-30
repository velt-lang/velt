//! The running version as a session knows it: its [`Facts`], and what its functions refer to by their
//! numbers. The two are of one program and stay together, whatever way a version comes to be the running
//! one: the numbers of another build of the same sources are others.

use velt_vir::vir::{Function, Program};

use super::facts::{Facts, FunctionRead, Read};
use super::kept::{self, Kept};

/// See the module docs.
pub(crate) struct Running {
    pub facts: Facts,
    /// What each function refers to, by index ([`kept::refs_of`]), where that was read with the facts,
    /// until [`Self::keep`] takes it.
    refs: Option<Vec<Box<[u32]>>>,
    /// [`Self::keep`] was given a program with other functions: what is told by comparison with that one
    /// says nothing of this version.
    pub is_another: bool,
}

impl Running {
    /// [`Facts::read`] of the version that is to run.
    pub fn read(
        program: &Program,
        known: Vec<Option<FunctionRead>>,
        check: impl Fn(usize, &Function) -> Result<(), Vec<String>> + Sync,
    ) -> Result<(Running, Read), Vec<String>> {
        let (facts, mut read) = Facts::read(program, known, check)?;
        let running = Running {
            facts,
            refs: Some(std::mem::take(&mut read.refs)),
            is_another: false,
        };
        Ok((running, read))
    }

    /// Of `program`, which was checked.
    pub fn of(program: &Program) -> Running {
        match Running::read(program, vec![], |_, _| Ok(())) {
            Ok((running, _)) => running,
            Err(errs) => unreachable!("ICE: no check, but {errs:?}"),
        }
    }

    /// [`Facts::update`].
    pub fn update(prev: &Facts, program: &Program, changed: &[usize]) -> Running {
        Running {
            facts: Facts::update(prev, program, changed),
            refs: None,
            is_another: false,
        }
    }

    /// What to keep of this version, which is `program`, to compare the next one with. `None`: `program`
    /// is another, whose functions have other numbers. The next version is then compared whole.
    pub fn keep(&mut self, program: &Program) -> Option<Kept> {
        self.is_another = !self.has_the_functions_of(program);
        if self.is_another {
            return None;
        }
        let refs = self
            .refs
            .take()
            .unwrap_or_else(|| crate::bodies::each(&program.funcs, |f| kept::refs(&f.whole())));
        debug_assert!(
            (refs.iter().zip(&program.funcs)).all(|(r, f)| *r == kept::refs(&f.whole())),
            "ICE: what was read of the running version is another's"
        );
        Some(Kept::of(program, &self.facts, refs))
    }

    /// Are this version's functions those of `program`, each with its number there? A look at the names
    /// alone, so it is made in every build of the compiler.
    fn has_the_functions_of(&self, program: &Program) -> bool {
        let refs = self.refs.as_ref();
        self.facts.funcs.len() == program.funcs.len()
            && refs.is_none_or(|refs| refs.len() == program.funcs.len())
            && (program.funcs.iter().enumerate())
                .all(|(i, f)| (self.facts.funcs.get(&f.symbol)).is_some_and(|own| own.index == i))
    }
}
