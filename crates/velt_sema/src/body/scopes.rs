//! What a function body being checked is in: its scopes (its loops are in `loop_facts`), the
//! variables a closure captured and the promise an async function returns.

use rustc_hash::FxHashMap;

use velt_common::Span;

use super::narrow::literal_facts::Known;
use crate::hir::{self, LocalId};

/// One value a local is known not to hold ([`Scope::excluded`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Excluded {
    Nothing(crate::hir::Nothing),
    Bool(bool),
    /// An object without this key (`FnCx::known_keys`): `"k" in x` held.
    Lacks(u32),
}

impl Excluded {
    /// Does a null check that holds say so too?
    pub(crate) fn by_non_null(self) -> bool {
        matches!(self, Excluded::Nothing(_))
    }

    /// The fact that `l` is not this.
    pub(crate) fn fact(self, l: LocalId) -> super::narrow::Fact {
        match self {
            Excluded::Nothing(n) => super::narrow::Fact::Excludes(l, n),
            Excluded::Bool(b) => super::narrow::Fact::NotBool(l, b),
            Excluded::Lacks(k) => super::narrow::Fact::HasKey(l, k),
        }
    }
}

#[derive(Default, Clone)]
pub(crate) struct Scope {
    pub names: FxHashMap<String, LocalId>,
    /// Option locals narrowed to their payload inside this scope.
    pub narrowed: Vec<LocalId>,
    /// Where the tests of field paths narrowed inside this scope are (`moved_elements`).
    pub tested_at: Vec<(LocalId, u32)>,
    /// `T | null | undefined` locals known not to hold this nothing inside this scope, and union
    /// locals known not to be `true`, or not `false`.
    pub excluded: Vec<(LocalId, Excluded)>,
    /// Union locals narrowed to some of their variants inside this scope (see `narrow::Fact`).
    pub members: Vec<(LocalId, Vec<u32>)>,
    /// Locals known to be of a subclass (`instanceof`), or one of some literals (`literal_facts`).
    pub classes: Vec<(LocalId, Known)>,
    /// Union locals that hold the member they are narrowed to because it was assigned to them
    /// (never a view, `crate::union_views`).
    pub held: Vec<LocalId>,
    /// Facts not assumed inside this scope: their locals are assigned by closures
    /// (`closure_assigned`).
    pub refused: Vec<(LocalId, super::closure_assigned::Refused)>,
    /// Source offset where the scope ends (its locals' visibility, for `crate::ide`).
    pub hi: u32,
}

impl super::FnCx<'_, '_> {
    /// Is `T | null | undefined` local `l` known not to hold nothing `n` here?
    pub fn excludes(&self, l: LocalId, n: crate::hir::Nothing) -> bool {
        let n = (l, Excluded::Nothing(n));
        self.f.scopes.iter().any(|s| s.excluded.contains(&n))
    }

    /// Is the object `l` holds known to have key `k` here?
    pub fn knows_key(&self, l: LocalId, k: u32) -> bool {
        let k = (l, Excluded::Lacks(k));
        self.f.scopes.iter().any(|s| s.excluded.contains(&k))
    }

    /// Is union local `l` known not to be `b` here?
    pub fn not_bool(&self, l: LocalId, b: bool) -> bool {
        let b = (l, Excluded::Bool(b));
        self.f.scopes.iter().any(|s| s.excluded.contains(&b))
    }

    /// The members of the union local `l` that aren't `boolean`.
    fn members_but_bool(&mut self, l: LocalId) -> Option<Vec<u32>> {
        let ty = self.local_ty(l);
        let members = (self.cx).union_members(self.cx.ty.core(ty).unwrap_or(ty))?;
        let rest = (0..).zip(&members).filter(|(_, m)| **m != self.cx.ty.bool_);
        Some(rest.map(|(i, _)| i).collect())
    }

    /// Assume that union local `l` is not `b`: with the other one ruled out too, it holds no
    /// `boolean`.
    pub(super) fn exclude_bool(&mut self, l: LocalId, b: bool) {
        let both = self.not_bool(l, !b);
        self.innermost_scope().excluded.push((l, Excluded::Bool(b)));
        if let (true, Some(vs)) = (both, self.members_but_bool(l)) {
            self.narrow(&super::narrow::Fact::Members(l, vs));
        }
    }
}

/// A captured variable of a closure frame.
#[derive(Clone)]
pub(crate) struct CaptureCx {
    pub outer: LocalId,
    pub inner: LocalId,
    pub mutated: bool,
    /// Where the closure first mutates it (for async closures, where that is an error).
    pub mutated_at: Option<Span>,
    /// The variable itself is given a value, not only a part of what it holds.
    pub replaced: bool,
    /// The variable was narrowed where the closure was created, and the closure body starts
    /// from that narrowing (so the body must not assign it).
    pub narrowed: bool,
    /// That narrowing: it holds in the whole body, also past branches that started before the
    /// capture was made (`FnCx::restore_narrowing`).
    pub start: super::locals::Narrowing,
    /// The keys the `object` it holds is known to have there (`Excluded::Lacks`).
    pub keys: Vec<Excluded>,
}

/// A promise an async function returns (`expr::tasks`, `async_returned`): the `return` stores
/// it in `slot` (`T | null`) and leaves the body's scopes with `break` [`ADOPT_LABEL`]; then
/// `value` (reading `bind`, the promise moved out of `slot`) is returned.
#[derive(Clone)]
pub(crate) struct Adopted {
    pub slot: LocalId,
    pub bind: LocalId,
    pub value: hir::Expr,
}

/// The label of the loop around the body of an async function that returns a promise.
pub(crate) const ADOPT_LABEL: &str = "<adopt>";

/// The keys the `object` local `l` holds is known to have (`Excluded::Lacks`).
pub(super) fn known_keys(scopes: &[Scope], l: LocalId) -> Vec<Excluded> {
    let known = |(x, e): &&(LocalId, Excluded)| *x == l && matches!(e, Excluded::Lacks(_));
    let all = scopes.iter().flat_map(|s| s.excluded.iter());
    all.filter(known).map(|x| x.1).collect()
}

/// Capture `inner`, the last of closure frame `f`, has these keys (`CaptureCx::keys`).
pub(super) fn add_known_keys(f: &mut super::Frame, inner: LocalId, keys: &[Excluded]) {
    if keys.is_empty() {
        return;
    }
    (f.scopes[0].excluded).extend(keys.iter().map(|k| (inner, *k)));
    if let Some(c) = f.captures.last_mut() {
        c.keys = keys.to_vec();
    }
}

/// Those of the captures again, in the closure's outermost scope (`FnCx::restore_narrowing`).
pub(super) fn keep_known_keys(root: &mut Scope, captures: &[CaptureCx]) {
    for c in captures {
        for k in &c.keys {
            if !root.excluded.contains(&(c.inner, *k)) {
                root.excluded.push((c.inner, *k));
            }
        }
    }
}
