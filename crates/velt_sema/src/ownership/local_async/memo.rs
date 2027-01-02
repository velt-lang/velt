//! What the walks that look for a change ([`super::changes`]) remember.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{DefId, LocalId, TyId};

use super::fed::Field;
use super::named::Dynamic;
use super::targets::Literals;

/// What the walks of one callback remember: whether a function changes its parameter (given
/// whether the argument may be the captured value itself), and whether one returns new values.
#[derive(Default)]
pub(super) struct Memo {
    pub(super) calls: FxHashMap<(DefId, usize, bool, TyId), Option<String>>,
    pub fresh: FxHashMap<DefId, bool>,
    /// What the values of a type may hold, one for all the walks of a pass.
    pub(super) types: Rc<super::held_types::HeldTypes>,
    /// Answers kept from one callback to the next (`super::settled`), for a check that only asks
    /// whether there is a change; `None`: each callback's walks are its own.
    pub settled: Option<super::settled::Settled>,
    /// For a walk that makes a message: what was settled before it. Where that is no change, the
    /// walk needn't look.
    pub(super) before: Option<super::settled::Settled>,
    /// The fields some code stores a value that is not new in (fed.rs), found once per check;
    /// `None`: any field may be.
    pub fed: std::rc::Rc<Option<FxHashSet<super::fed::Field>>>,
    /// Every field is taken to be one of `fed`, which isn't known yet: what is found is all that is
    /// with it, and more.
    pub any_field: bool,
    /// The functions object literals store in their fields (targets.rs), found once per check.
    pub lits: std::rc::Rc<super::targets::Literals>,
    /// Where each field fed by key was first fed (keyed.rs), for the error.
    pub fed_sites: std::rc::Rc<FxHashMap<super::fed::Field, super::keyed::Site>>,
    /// The site of the field fed by key that the last [`super::reach::reaches`] went through.
    pub via_site: Option<super::keyed::Site>,
    /// Roots of the outermost body whose reads carry no use mode: module-level variables read
    /// as locals (`super::worker_roots`). A call given one is judged by what its callee does to
    /// that parameter, as mutation inference gave no mode at the call.
    pub modeless: FxHashSet<LocalId>,
    /// A container a reached value is stored in (`out.push(x)`, `box.f = x`) is reached too: the
    /// checks that report an error do so, conservatively; the answers that change code
    /// generation (`super::record`) don't.
    pub held: bool,
    /// Only a change that is known counts (`super::spawned`): a part of a type that may be anything
    /// (`any`, a type parameter) is not taken to hold the root.
    pub exact: bool,
    /// Of those, the module constants that hold a function.
    pub fns: FxHashMap<LocalId, DefId>,
    /// A deep copy that the body at hand makes holds nothing of the root (`super::deep_copies`).
    pub apart: bool,
    /// How many closures the walk is in to see what they return ([`super::reach`]).
    pub closures: u8,
    /// Every change of a root is wanted, not only the first (`super::worker_late`).
    pub every: bool,
    /// Calls are followed however deep they go (`super::record`): what a walk cut short at
    /// [`super::changes::MAX_DEPTH`] found is not kept, so each closure walked all it reaches again.
    pub deep: bool,
    /// Only a walk that saw everything says that nothing changes: one that is cut short says that
    /// something does, and a parameter its function assigns is taken to be what it was given.
    pub whole: bool,
    /// Only a change that is certain counts: on every way through each function on the way there, where each
    /// name of the object keeps the value it was given (another may be one of the other value), and of the
    /// object itself (what a new value holds may be another).
    pub certain: bool,
    /// Each type's walks are its own: no answer another type gave is taken.
    pub alone: bool,
    /// An answer another type gave is compared with a walk for the own type (`super::settled`).
    pub checked: bool,
}

/// The classes below each class, by it ([`super::types::subclass_map`]).
type Below = FxHashMap<DefId, Vec<DefId>>;

/// What the passes of [`super`] found of the whole program, once for all of one pass.
#[derive(Clone, Default)]
pub(crate) struct WholeProgram {
    /// With how many definitions there were.
    below: RefCell<Option<(usize, Rc<Below>)>>,
    dynamic: OnceCell<Rc<Dynamic>>,
    lits: OnceCell<Rc<Literals>>,
    /// The fields some code stores a value that is not new in ([`super::fed::fed_fields`]).
    fed: OnceCell<Option<Rc<FxHashSet<Field>>>>,
    /// The functions of the packages are looked into as the program's own are, for a closure of a
    /// package's (`super::package_closures`).
    pub(super) into_packages: bool,
}

impl WholeProgram {
    pub(super) fn below(&self, cx: &Ctx) -> Rc<Below> {
        let mut known = self.below.borrow_mut();
        match &*known {
            Some((n, below)) if *n == cx.info.len() => below.clone(),
            _ => {
                let below = Rc::new(super::types::subclass_map(cx));
                *known = Some((cx.info.len(), below.clone()));
                below
            }
        }
    }

    /// The function values and calls of the program ([`Literals::scan`]). Asked before a body is
    /// taken out of `cx.defs`.
    pub(super) fn literals(cx: &Ctx) -> Rc<Literals> {
        (cx.local_async.lits)
            .get_or_init(|| Rc::new(Literals::scan(cx)))
            .clone()
    }

    /// [`WholeProgram::literals`], where something asked for them before.
    pub(super) fn known_literals(cx: &Ctx) -> Option<Rc<Literals>> {
        cx.local_async.lits.get().cloned()
    }

    /// The fields fed by `keyed` or by a store the code writes; `None`: any may be. Asked as
    /// [`WholeProgram::literals`] is.
    pub(super) fn fed(
        cx: &mut Ctx,
        keyed: impl Iterator<Item = Field>,
    ) -> Option<FxHashSet<Field>> {
        if cx.local_async.fed.get().is_none() {
            let stored = super::fed::fed_fields(cx).map(Rc::new);
            let _ = cx.local_async.fed.set(stored);
        }
        let stored = cx.local_async.fed.get()?.clone()?;
        let mut fed = FxHashSet::clone(&stored);
        fed.extend(keyed);
        Some(fed)
    }

    /// What the program converts to dynamic values and back ([`super::named::dynamic`]).
    pub(super) fn dynamic(&self, cx: &Ctx) -> Rc<Dynamic> {
        self.dynamic
            .get_or_init(|| Rc::new(super::named::dynamic(cx)))
            .clone()
    }

    /// The same and the function values, as a kept check found them.
    pub(super) fn found_before(&self, lits: Rc<Literals>, d: Dynamic) {
        let _ = self.lits.set(lits);
        self.found(d);
    }

    /// What is converted, found with something else.
    pub(super) fn found(&self, d: Dynamic) {
        let _ = self.dynamic.set(Rc::new(d));
    }
}
