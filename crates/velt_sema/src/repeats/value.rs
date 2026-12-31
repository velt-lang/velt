//! What the walk knows of a value: what it depends on, and what it is.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::hir::{DefId, LocalId};

/// What a value depends on. Texts are for people and tests; a place is its path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deps {
    pub places: BTreeSet<String>,
    /// What can change and is no place: such a value belongs to every change.
    pub loose: BTreeSet<String>,
    /// Why some of what it reads isn't known.
    pub unknown: BTreeSet<String>,
}

impl Deps {
    pub fn add(&mut self, o: &Deps) {
        self.places.extend(o.places.iter().cloned());
        self.loose.extend(o.loose.iter().cloned());
        self.unknown.extend(o.unknown.iter().cloned());
    }

    pub(super) fn with(mut self, o: &Deps) -> Deps {
        self.add(o);
        self
    }
}

/// The variables of a running function, by its own numbers.
pub(super) type Env = Rc<RefCell<FxHashMap<LocalId, Val>>>;

#[derive(Clone, Debug)]
pub(super) enum Kind {
    /// A number, a text, …: nothing to look into.
    Plain,
    /// The object that stands at this path, from what stays the same.
    At(String),
    /// The object the maker was given: each field is a place.
    Given(String),
    /// The argument of the maker, with that object in this field.
    Handed(String),
    /// Made in this run, by this run alone.
    Fresh,
    /// The same, with each field known.
    Fields(Vec<Val>),
    /// A function, with the variables of the one it is written in.
    Fn(DefId, Option<Env>),
    /// A variable from outside that is assigned somewhere.
    Assigned(String),
    /// An object from outside, by a way that isn't known.
    Lost(String),
}

#[derive(Clone, Debug)]
pub(super) struct Val {
    pub deps: Deps,
    pub kind: Kind,
}

impl Val {
    pub fn plain() -> Val {
        Val::of(Kind::Plain)
    }

    pub fn of(kind: Kind) -> Val {
        Val {
            deps: Deps::default(),
            kind,
        }
    }

    pub fn with(mut self, deps: &Deps) -> Val {
        self.deps.add(deps);
        self
    }

    /// One of the two: which, isn't known.
    pub fn or(self, o: Val) -> Val {
        let deps = self.deps.with(&o.deps);
        let kind = match (self.kind, o.kind) {
            (Kind::Plain, Kind::Plain) => Kind::Plain,
            (Kind::At(a), Kind::At(b)) if a == b => Kind::At(a),
            (Kind::Given(a), Kind::Given(b)) if a == b => Kind::Given(a),
            (Kind::Handed(a), Kind::Handed(b)) if a == b => Kind::Handed(a),
            (Kind::Fresh, Kind::Fresh | Kind::Plain) | (Kind::Plain, Kind::Fresh) => Kind::Fresh,
            (Kind::Fields(a), Kind::Fields(b)) if a.len() == b.len() => {
                Kind::Fields(a.into_iter().zip(b).map(|(a, b)| a.or(b)).collect())
            }
            (Kind::Fn(a, x), Kind::Fn(b, y))
                if a == b
                    && match (&x, &y) {
                        (None, None) => true,
                        (Some(x), Some(y)) => Rc::ptr_eq(x, y),
                        _ => false,
                    } =>
            {
                Kind::Fn(a, x)
            }
            // `x ?? null`, `ok && x`: nothing, or that one.
            (k, Kind::Plain) | (Kind::Plain, k) => k,
            _ => Kind::Lost("one of several".to_string()),
        };
        Val { deps, kind }
    }
}
