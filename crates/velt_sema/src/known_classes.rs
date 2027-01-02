//! The prelude's classes that a check asks for most, each kept once it was found (`crate::known`).

use crate::ctx::Ctx;
use crate::hir::DefId;

/// The prelude classes the checker asks for most (at every method call, every Copy check),
/// remembered by [`Ctx::prelude_class`] once found instead of looked up by name each time.
#[derive(Clone, Copy)]
pub(crate) enum PreludeClass {
    Generator,
    AsyncGenerator,
    Mutex,
    RwLock,
    Map,
    Set,
    Record,
    Date,
    Error,
    Proxy,
}

impl PreludeClass {
    /// Those [`Ctx::prelude_adt`] is asked for by name at every call, member or field.
    pub(crate) fn named(name: &str) -> Option<PreludeClass> {
        Some(match name {
            "Map" => PreludeClass::Map,
            "Set" => PreludeClass::Set,
            "Record" => PreludeClass::Record,
            "Date" => PreludeClass::Date,
            "Error" => PreludeClass::Error,
            "Proxy" => PreludeClass::Proxy,
            _ => return None,
        })
    }
}

/// The defs of the [`PreludeClass`]es found so far.
#[derive(Clone, Default)]
pub(crate) struct PreludeClasses {
    found: [std::cell::OnceCell<DefId>; 10],
    lacks: Lacks,
}

/// Which the prelude lacks while it has `.0` names, a bit each: most programs load few of them.
#[derive(Clone, Default)]
struct Lacks(std::cell::Cell<(usize, u16)>);

impl Lacks {
    /// Is it known that a prelude of `names` names lacks `c`?
    fn has(&self, names: usize, c: PreludeClass) -> bool {
        let (then, which) = self.0.get();
        then == names && which & (1 << c as u16) != 0
    }

    fn note(&self, names: usize, c: PreludeClass) {
        let (then, which) = self.0.get();
        let which = if then == names { which } else { 0 };
        self.0.set((names, which | 1 << c as u16));
    }
}

impl Ctx<'_> {
    /// [`Self::prelude_adt`] of `c`, kept once found: a prelude class's def never changes, and
    /// one not loaded yet is looked up again once the prelude has more names.
    pub(crate) fn prelude_class(&self, c: PreludeClass) -> Option<DefId> {
        let cell = &self.prelude_classes.found[c as usize];
        if let Some(d) = cell.get() {
            return Some(*d);
        }
        let name = match c {
            PreludeClass::Generator => "Generator",
            PreludeClass::AsyncGenerator => "AsyncGenerator",
            PreludeClass::Mutex => "Mutex",
            PreludeClass::RwLock => "RwLock",
            PreludeClass::Map => "Map",
            PreludeClass::Set => "Set",
            PreludeClass::Record => "Record",
            PreludeClass::Date => "Date",
            PreludeClass::Error => "Error",
            PreludeClass::Proxy => "Proxy",
        };
        let (names, lacks) = (self.prelude.len(), &self.prelude_classes.lacks);
        if lacks.has(names, c) {
            return None;
        }
        if !self.prelude.contains_key(name) {
            lacks.note(names, c);
        }
        let d = self.find_prelude_adt(name)?;
        Some(*cell.get_or_init(|| d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a prelude lacks is known of that prelude only: with more names it may have the class.
    #[test]
    fn a_class_the_prelude_lacked_is_asked_for_again_when_it_has_more_names() {
        let lacks = Lacks::default();
        assert!(!lacks.has(0, PreludeClass::Map));
        lacks.note(3, PreludeClass::Map);
        lacks.note(3, PreludeClass::Proxy);
        assert!(lacks.has(3, PreludeClass::Map) && lacks.has(3, PreludeClass::Proxy));
        assert!(!lacks.has(3, PreludeClass::Set) && !lacks.has(4, PreludeClass::Map));
        lacks.note(4, PreludeClass::Set);
        assert!(lacks.has(4, PreludeClass::Set) && !lacks.has(4, PreludeClass::Map));
    }
}
