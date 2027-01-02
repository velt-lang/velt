//! The functions made values.

use std::hash::{Hash, Hasher};

use velt_sema::hir::{DefId, TyId};

#[cfg(test)]
thread_local! {
    /// How often one was compared with another.
    pub(crate) static MADE_COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A function made a value, or the generator a generator function's call gives.
#[derive(Clone, Debug, Eq)]
pub(super) struct Made {
    pub(super) ty: TyId,
    pub(super) of: DefId,
    pub(super) generator: bool,
    /// It throws whatever its type arguments are.
    pub(super) throws: bool,
    /// The function types it throws by, in the type parameters `ty` is written with.
    pub(super) by: Vec<TyId>,
}

impl Made {
    fn parts(&self) -> (TyId, DefId, bool, bool, &[TyId]) {
        (self.ty, self.of, self.generator, self.throws, &self.by)
    }
}

impl PartialEq for Made {
    fn eq(&self, other: &Made) -> bool {
        #[cfg(test)]
        MADE_COMPARED.set(MADE_COMPARED.get() + 1);
        self.parts() == other.parts()
    }
}

impl Hash for Made {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.parts().hash(state);
    }
}
