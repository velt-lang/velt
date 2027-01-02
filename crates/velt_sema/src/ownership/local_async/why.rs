//! Why a value crosses a thread boundary ([`super::graph`]): the boundary, where it is, and the
//! type carrying the value there, with the order in which reasons are preferred.

use velt_common::Span;

use crate::hir::{DefId, LocalId, TyId};

use super::graph::Site;

/// Where a value leaves the task that made it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Boundary {
    /// Spawned: a closure literal, the callee or an argument of a spawned call.
    Spawn,
    /// `shared(...)`.
    Shared,
    /// The value of a `Mutex`, which other threads lock once it is shared.
    Mutex,
    /// A channel send.
    Channel,
    /// A value that settles a promise, which another task may await.
    Settle,
    /// Installed on the workers (`Intrinsic::WorkerInstall`, #5224): each worker runs its own copy,
    /// made once. Not a crossing for the heap-by-type part (`Propagation::root`): what the value
    /// reaches is copied with it, not shared with another thread.
    Install,
}

/// Whose code a call is in.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Home {
    Program,
    /// A package the program depends on.
    Package,
    Std,
}

impl Home {
    pub(super) fn of(cx: &crate::ctx::Ctx, module: usize) -> Home {
        let scope = &cx.scopes[module];
        match (scope.is_std, scope.is_library) {
            (true, _) => Home::Std,
            (_, true) => Home::Package,
            _ => Home::Program,
        }
    }

    pub(super) fn library(self) -> bool {
        self != Home::Program
    }
}

/// Why a value crosses: the boundary, where (in the program when the boundary is in a library, std
/// or a package it depends on: the call into it), and the type that carries it there when the value
/// is reached through the heap.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Why {
    pub span: Span,
    pub boundary: Boundary,
    /// `span` is in a library (std or a package the program depends on).
    pub library: bool,
    /// `span` is in std, and no package handed std the value.
    pub std: bool,
    /// The boundary is in a library, reached through the program's call at `span`: a library
    /// function that hands a callback to other threads runs a copy of it on each (a server's
    /// handler, a connection per task).
    pub in_library: bool,
    /// A value of this type reaches the boundary, and the closure is stored in it.
    pub via: Option<TyId>,
    /// While the reason is inside a library (`library`): how many calls deep the path from the
    /// boundary is in functions it entered through their results (`Node::Ret`), whose callers are
    /// that many calls up the path ([`Why::step`]).
    pub depth: u8,
    /// `shared(...)` of a value holding the function, not of the function itself.
    pub in_value: bool,
    /// The value was made a dynamic one at this conversion, to this type (`Graph::dynamic`; none:
    /// thrown, and caught as one), and crosses because a value of a dynamic type does (#2865).
    pub made_dyn: Option<(Span, Option<TyId>)>,
    /// The field, of an object that crosses, holding the dynamic values (`made_dyn`) in a container
    /// (an `unknown[]`): its class or object type, and its index there.
    pub field: Option<(DefId, u32)>,
    /// The variable of a dynamic type, with its function, that std's generic code gave the value
    /// (`super::from_std`): what it holds isn't known, so it stands for everything made dynamic.
    pub given: Option<(DefId, LocalId)>,
    /// Only an error crosses: the value goes where its type is an error's class, and is of a type
    /// here that says nothing (`super::as_error`).
    pub error: bool,
    /// The reason is inside std and got to one of std's own closures by its type alone
    /// ([`Why::kept`]): it stays in std.
    pub kept: bool,
}

impl Why {
    /// A reason that names only a place: for a walk of types whose reasons nothing reads.
    pub(super) fn at(span: Span) -> Why {
        Why {
            span,
            boundary: Boundary::Channel,
            library: false,
            std: false,
            in_library: false,
            via: None,
            depth: 0,
            in_value: false,
            made_dyn: None,
            field: None,
            given: None,
            error: false,
            kept: false,
        }
    }

    /// `self` for a closure of std's own that a boundary inside std (`std`) reaches by its type
    /// alone. std's fields of a function type have no node for what is stored in them
    /// (`graph::fn_field_key`), so a function std reads from one and sends to another thread
    /// stands for every closure of that shape std keeps, and says nothing of which call made it.
    /// What such a closure captured crosses inside std, and the reason doesn't go on to the
    /// callers outside it ([`Why::step`]), nor to what they made dynamic
    /// (`Propagation::cross_made`): the setter a program hands to `Object.defineProperty`, which
    /// std wraps in a closure of its own, is not among the functions std shares for its sockets
    /// because the two have one shape. What a caller hands std gets to a boundary there along
    /// the graph. A package's closure matched this way still speaks for its callers: a package
    /// may keep a wrapper around the caller's function in a list and spawn it.
    pub(super) fn kept(self) -> Why {
        Why {
            kept: self.library && self.std,
            ..self
        }
    }

    /// `self` at a node of a package's function (`package`), or of another's: what crosses in a
    /// package crosses there, not in std alone. One kept in std stays std's wherever it gets.
    pub(super) fn on_node(self, package: bool) -> Why {
        Why {
            std: self.std && (!package || self.kept),
            ..self
        }
    }

    /// Is the value handed to another task, which runs a sync closure held in it on a copy of what
    /// it captured, so that a change the closure makes is refused: sent on a channel, run by a
    /// library's spawn, or installed on the workers? What a `Mutex` holds, a value the program spawns and one that settles a
    /// promise say nothing against such a closure, so none of them may stand for a channel the
    /// value reaches too (#6125); `shared` has a walk of its own (`Propagation::shared`).
    pub(super) fn hands_over(&self) -> bool {
        matches!(self.boundary, Boundary::Channel | Boundary::Install)
            || self.in_library && self.boundary == Boundary::Spawn
    }

    /// Does `self` tell more of a node that crosses for `old`: it hands the value over, `old`
    /// doesn't?
    pub(super) fn replaces(&self, old: &Why) -> bool {
        self.hands_over() && !old.hands_over() && (old.library || !self.library)
    }

    /// Is a crossing value that may hold a closure literal looked for by type: the literal is
    /// `stored` in the heap and crosses nowhere yet, or it crosses for `known`, which doesn't hand
    /// it over, and it is a `sync` one that does where a value handed over holds it? What a
    /// `Mutex` holds may be sent from there (#6125), as what is stored may.
    pub(super) fn sought(known: Option<Why>, stored: bool, sync: bool) -> bool {
        match known {
            None => stored,
            Some(w) => sync && !w.hands_over() && (stored || w.boundary == Boundary::Mutex),
        }
    }

    /// The order in which reasons are preferred: one in user code, one that hands the value over
    /// ([`Self::hands_over`]), the earliest, and between two at one place one that doesn't go
    /// through a dynamic value (the more direct), nor through one std gave, then the holder whose name sorts first, so that
    /// the choice never depends on how types happen to be numbered.
    pub(super) fn rank(
        &self,
        cx: &crate::ctx::Ctx,
    ) -> (bool, bool, bool, u32, u32, u8, bool, bool, String) {
        let via = self.via.map(|t| cx.display(t)).unwrap_or_default();
        (
            self.library,
            self.std,
            !self.hands_over(),
            self.span.file.0,
            self.span.lo,
            self.depth,
            self.made_dyn.is_some(),
            self.given.is_some(),
            via,
        )
    }

    /// `self.rank(cx) < other.rank(cx)`, naming the holders only when the rest is equal.
    pub(super) fn before(&self, other: &Why, cx: &crate::ctx::Ctx) -> bool {
        let key = |w: &Why| {
            (
                w.library,
                w.std,
                !w.hands_over(),
                w.span.file.0,
                w.span.lo,
                w.depth,
                w.made_dyn.is_some(),
                w.given.is_some(),
            )
        };
        match key(self).cmp(&key(other)) {
            std::cmp::Ordering::Equal if self.via != other.via => self.rank(cx) < other.rank(cx),
            o => o.is_lt(),
        }
    }

    /// `self`, followed from a node to a value flowing into it: `into_ret` when that value is
    /// what a function returns (the path enters the function from its call), `site` the call
    /// passing it when it is an argument (the path leaves a function for its caller). A boundary
    /// inside a library is reported at the program's call into it. `None` for a path no run
    /// takes: one that entered a function through its result, from a call in the library, and
    /// leaves it through a parameter for the program, a caller of another call of it. The graph
    /// has one node per function, not per call, so without this a library helper that the
    /// boundary's code and the program both call (a result flowing to the boundary) would take
    /// what the program passes to it across too.
    pub(super) fn step(self, into_ret: bool, site: Site) -> Option<Why> {
        if !self.library {
            return Some(self);
        }
        // One kept in std follows a value only to a call in std.
        if self.kept && site.is_some_and(|(_, home)| home != Home::Std) {
            return None;
        }
        let w = match site {
            Some((span, Home::Program)) if self.depth == 0 => Why {
                span,
                library: false,
                std: false,
                in_library: true,
                ..self
            },
            Some((_, Home::Program)) => return None,
            Some((_, home)) => Why {
                depth: self.depth.saturating_sub(1),
                std: self.std && home == Home::Std,
                ..self
            },
            None => self,
        };
        Some(match into_ret && w.library {
            true => Why {
                depth: w.depth.saturating_add(1),
                ..w
            },
            false => w,
        })
    }

    /// `self` for the values a spawned call's function returns: the path starts inside it, one
    /// call deep.
    pub(super) fn entered(self) -> Why {
        match self.library {
            true => Why { depth: 1, ..self },
            false => self,
        }
    }
}

/// May the crossing types of `w` (the function types a value crossing there holds) stand for
/// closure literal `c` stored in the heap? A library's closures, yes. The program's closures only
/// when `w` is in the program: a boundary inside a library (`w.library`) reaches what the program
/// hands to the library through the graph, as a value passed at the program's call into it
/// ([`Why::step`]), and the types of what the library makes there itself only hold the
/// library's own closures. Matching those by shape alone would make every program closure stored
/// in a `(() => void) | null` cross once a library spawns anything holding such a field (fetch's
/// HTTP/2 session and its `onClose`). So with a package's closures and a boundary in std
/// (`w.std`): the table std shares for open files holds the closures std wakes its readers with, not
/// every `() => void` of every package.
pub(super) fn heap_reaches(cx: &crate::ctx::Ctx, w: &Why, c: crate::hir::DefId) -> bool {
    !w.library
        || cx.try_fn(c).is_some_and(|i| match w.std {
            true => cx.scopes[i.module].is_std,
            false => cx.scopes[i.module].is_library,
        })
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Why {
        span, boundary, library, std, in_library, via, depth, in_value, made_dyn, field, given, error,
        kept,
    }
}
crate::units::codec::enums! {
    Boundary {
        0 => Spawn,
        1 => Shared,
        2 => Mutex,
        3 => Channel,
        4 => Settle,
        5 => Install,
    }
}
