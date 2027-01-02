//! The views of objects a program makes.

use velt_common::Span;

use super::{DefId, TyId};

/// What the names of the conversions to a method of an object literal begin with
/// (`Program::any_fn_views`): its type takes the object first.
pub const METHOD_VIEW: &str = "<any as method ";

/// The conversions that make an object a view at an object type of another layout
/// (hir_encodings.md): an `AnyTo` at one of `casts`, or in one of `getters`, of
/// an object of type `.0` of one of `pairs` to its `.1`. Any other conversion, and of any
/// other object, makes none.
#[derive(Clone, Debug, Default)]
pub struct ObjectViews {
    pub pairs: Vec<(TyId, TyId)>,
    /// The fields of those that the program writes a value to which the object's own field may not
    /// hold: the write stops there, and its `TypeError` names the field and both types.
    /// And those of literals (a union's tag) that it writes: the object's field takes any value of its
    /// type, and a union's value that is a view asks it which member it is (velt_vir `live_tags.rs`).
    pub tested: Vec<(TyId, TyId, String)>,
    /// The literal fields of the members of a union that the program converts an `any` to, where it makes
    /// proxies: the `get` of one answers what the tag is at each read (velt_vir `live_tags.rs`). Additive.
    pub proxied_tags: Vec<(TyId, String)>,
    /// The fields of an object that a view of the pair converts as it is made, so that a value which is
    /// none of the view's is a `TypeError` of the conversion, not of a read (velt_vir `any_view/walk.rs`);
    /// with the kinds of values that pass: a bit each, `undefined`, `null`, a boolean, a number, a string,
    /// a symbol, a function and an object.
    pub walked: Vec<(TyId, TyId, (String, u32))>,
    /// By the span of the value converted.
    pub casts: Vec<Span>,
    pub getters: Vec<DefId>,
    /// The object types no object of another type is copied to: one that isn't a view is no value
    /// of the type (a `TypeError`), as a write to the copy would be lost.
    pub uncopied: Vec<TyId>,
    /// The same of the parts read through a view: no object of type `.0` is copied to `.1` there.
    pub unkept: Vec<(TyId, TyId)>,
    /// The object types of `Program::extra_keys` that a write through a view adds a key to, or whose
    /// objects a spread reads or makes, sorted: these keep the keys in a program with proxies too.
    pub extended: Vec<DefId>,
    /// Any conversion of any object may make one, as in a program that makes proxies: an object
    /// literal with accessors is a view at a type known only per instantiation.
    pub anywhere: bool,
    /// The conversions to a type with a `length` that take a string too, by the span of the value
    /// converted: only members of the result are read, so a new object with the string's `length`
    /// is as good as the string. Any other such conversion of a string is a `TypeError`.
    pub strings: Vec<Span>,
}
