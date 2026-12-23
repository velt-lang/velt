//! The nodes of the graph and what numbers some of them.

use velt_common::Span;

use crate::hir::{DefId, LocalId};

use super::Why;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(in crate::ownership::local_async) enum Node {
    /// The closure literal `def` (its value where it is created).
    Lit(DefId),
    Local(DefId, LocalId),
    /// What function `def` returns.
    Ret(DefId),
    /// Argument `1` of the call through a function value numbered `0` (`Graph::indirect`).
    Arg(u32, u32),
    /// Argument `1` of the call of an `any` numbered `0` (`Graph::untyped_calls`).
    UntypedArg(u32, u32),
    /// The value called, or the receiver, in the call of an `any` numbered `0`.
    UntypedCallee(u32),
    /// What the program stores in the fields of dynamic type (`any`, `unknown`) of one
    /// [`FieldKey`], entry `0` of `Graph::dyn_fields`.
    DynField(u32),
    /// The value stored in a member of an `any`, entry `0` of `Graph::any_stores`.
    AnyStore(u32),
    /// The module constant or variable `def`, of a dynamic type.
    Global(DefId),
    /// Argument `1` of the dispatched call numbered `0` (`Graph::dispatched_calls`).
    DArg(u32, u32),
    /// The function value called by the call through a function value numbered `0`.
    Callee(u32),
    /// The value made a dynamic one (`any`, `unknown`, `object`, `Function`) by the conversion
    /// numbered `0` (`Graph::dynamic`): it passes through to where the converted value goes.
    Dyn(u32),
    /// The value matched by the `match` numbered `0` (`Graph::scrutinees`), when it isn't a
    /// local: its bindings take its values (#2893).
    Scrut(u32),
    /// A value of a dynamic type taken as another (`u as any`), numbered by the node.
    Conv(u32),
    /// The value the `transfer` numbered `0` settles a promise with (`Graph::settles`): it
    /// crosses once the function holding the `transfer` may run off its task.
    Settle(u32),
}

/// A `transfer` settling a promise from another task (std's `resolve` off the promise's home):
/// its value's node, the function it is in, and why its value crosses once that function may
/// run off its task ([`super::super::settles`]).
#[derive(Clone, Copy)]
pub(in crate::ownership::local_async) struct Settle {
    pub node: usize,
    pub owner: DefId,
    pub why: Why,
}

/// A dispatched call.
#[derive(Clone)]
pub(in crate::ownership::local_async) struct Dispatched {
    /// What it chooses its method from.
    pub slot: super::super::unknown_callees::Slot,
    /// The methods it may reach.
    pub methods: Vec<DefId>,
    /// The argument node at each position (none for the receiver).
    pub args: Vec<Option<usize>>,
    pub span: Span,
    /// The call is in a library.
    pub library: bool,
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Settle { node, owner, why, }
    Dispatched { slot, methods, args, span, library, }
}
crate::units::codec::enums! {
    @fielded Node {
        0 => Lit(f0),
        1 => Local(f0, f1),
        2 => Ret(f0),
        3 => Arg(f0, f1),
        4 => UntypedArg(f0, f1),
        5 => UntypedCallee(f0),
        6 => DynField(f0),
        7 => AnyStore(f0),
        8 => Global(f0),
        9 => DArg(f0, f1),
        10 => Callee(f0),
        11 => Dyn(f0),
        12 => Scrut(f0),
        13 => Conv(f0),
        14 => Settle(f0),
    }
}
