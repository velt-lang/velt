//! A function's local.

use super::{LocalDebug, Ty};

/// A local. A large program has millions, and of fifty one has a name: what few have is behind a pointer.
#[derive(Clone, Debug)]
pub struct LocalDecl {
    pub ty: Ty,
    told: Option<Box<Told>>,
    /// A pointer to a counted object it holds no reference of: the object it was read from keeps
    /// it alive (invariant 15).
    pub lent: bool,
    /// The address of the count word of an object that is alive wherever this is used to count it
    /// up: the count it reads then is at least 1 (invariant 16).
    pub counts_live: bool,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<LocalDecl>() == 24);

/// What is told of a local that stands for something in the source.
#[derive(Clone, Debug, Default)]
struct Told {
    name: Option<String>,
    debug: Option<LocalDebug>,
}

impl LocalDecl {
    /// A local of type `ty`, named `name` in the source (`None` for temporaries).
    pub fn new(ty: Ty, name: Option<String>) -> Self {
        let told = name.map(|name| {
            Box::new(Told {
                name: Some(name),
                debug: None,
            })
        });
        LocalDecl {
            ty,
            told,
            lent: false,
            counts_live: false,
        }
    }

    pub fn with_debug(mut self, debug: Option<LocalDebug>) -> Self {
        self.set_debug(debug);
        self
    }

    /// Source name for debugging, if any.
    pub fn name(&self) -> Option<&str> {
        self.told.as_ref()?.name.as_deref()
    }

    /// The source variable this local holds, for debuggers (invariant 10).
    pub fn debug(&self) -> Option<&LocalDebug> {
        self.told.as_ref()?.debug.as_ref()
    }

    pub fn debug_mut(&mut self) -> Option<&mut LocalDebug> {
        self.told.as_mut()?.debug.as_mut()
    }

    pub fn set_name(&mut self, name: Option<String>) {
        self.tell(name.is_some(), |told| told.name = name);
    }

    pub fn set_debug(&mut self, debug: Option<LocalDebug>) {
        self.tell(debug.is_some(), |told| told.debug = debug);
    }

    /// [`Self::debug`], which it has no more.
    pub fn take_debug(&mut self) -> Option<LocalDebug> {
        let debug = self.told.as_mut()?.debug.take();
        self.set_debug(None);
        debug
    }

    /// `change` of what is told. One that tells nothing (`some`) makes no room for it, and one of which
    /// nothing is told any more has none.
    fn tell(&mut self, some: bool, change: impl FnOnce(&mut Told)) {
        if some || self.told.is_some() {
            change(self.told.get_or_insert_default());
        }
        self.told.take_if(|t| t.name.is_none() && t.debug.is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::super::{DebugTyId, SrcLoc};
    use super::*;

    #[test]
    fn what_is_told_of_a_local_comes_and_goes_alone() {
        let debug = LocalDebug {
            decl: SrcLoc {
                file: 0,
                line: 3,
                col: 5,
            },
            end: None,
            ty: DebugTyId(7),
            by_ref: false,
            param: true,
        };
        let mut l = LocalDecl::new(Ty::I64, None);
        l.set_name(None);
        assert!(l.told.is_none() && l.name().is_none() && l.debug().is_none());
        l.set_debug(Some(debug.clone()));
        assert_eq!((l.name(), l.debug()), (None, Some(&debug)));
        l.set_name(Some("n".into()));
        assert_eq!((l.name(), l.debug()), (Some("n"), Some(&debug)));
        assert_eq!(l.take_debug(), Some(debug));
        assert_eq!((l.name(), l.debug()), (Some("n"), None));
        l.set_name(None);
        assert!(l.told.is_none(), "nothing told, no room");
    }
}
