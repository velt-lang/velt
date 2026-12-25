//! What the walks that look for a change ([`super::changes`]) remember.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::{DefId, LocalId, TyId};

/// What the walks of one callback remember: whether a function changes its parameter (given
/// whether the argument may be the captured value itself), and whether one returns new values.
#[derive(Default)]
pub(super) struct Memo {
    pub(super) calls: FxHashMap<(DefId, usize, bool, TyId), Option<String>>,
    pub fresh: FxHashMap<DefId, bool>,
    /// The types a value of a type may hold (itself, its fields, elements, …).
    pub holds: FxHashMap<TyId, std::rc::Rc<FxHashSet<TyId>>>,
    /// Whether a value of one type can hold one of another ([`super::reach::can_hold`]).
    pub can_hold: FxHashMap<(TyId, TyId), bool>,
    /// Answers kept from one callback to the next (`super::settled`), for a check that only asks
    /// whether there is a change; `None`: each callback's walks are its own.
    pub settled: Option<super::settled::Settled>,
    /// The fields some code stores a value that is not new in (fed.rs), found once per check;
    /// `None`: any field may be.
    pub fed: std::rc::Rc<Option<FxHashSet<super::fed::Field>>>,
    /// The functions object literals store in their fields (targets.rs), found once per check.
    pub lits: std::rc::Rc<super::targets::Literals>,
    /// Where each field fed by key was first fed (keyed.rs), for the error.
    pub fed_sites: std::rc::Rc<FxHashMap<super::fed::Field, super::keyed::Site>>,
    /// The site of the field fed by key that the last [`super::reach::reaches`] went through.
    pub via_site: Option<super::keyed::Site>,
    /// The types of the values one of a type holds that can change (passed.rs `data`, also by its
    /// `out`); `None`: any.
    pub data: FxHashMap<(TyId, bool), Option<std::rc::Rc<Vec<TyId>>>>,
    /// `super::holds::dynamic`, found once per check.
    pub converted: std::rc::Rc<std::cell::OnceCell<super::holds::Dynamic>>,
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
    /// How many closures the walk is in to see what they return ([`super::reach`]).
    pub closures: u8,
    /// Every change of a root is wanted, not only the first (`super::worker_late`).
    pub every: bool,
}
