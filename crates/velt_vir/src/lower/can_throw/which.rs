//! Which definitions what throws is asked of in a way of their own.

use velt_sema::hir::{self, Def, DefId, Program, TyId, TyKind};

use super::solve::Solver;
use super::texts;

/// Does a call of `d` throw nothing by itself: is it a generator, whose errors come out of its
/// steps, or an async function, whose errors are its promise's?
pub(super) fn quiet_call(p: &Program, d: DefId) -> bool {
    matches!(p.def(d), Def::Fn(f) if f.is_generator || f.is_async)
}

/// The class highest above `d` whose table has the slot `slot` of `d`'s.
pub(super) fn slot_class(p: &Program, d: DefId, slot: u32) -> DefId {
    let mut at = d;
    while let Def::Adt(a) = p.def(at) {
        let Some(TyKind::Adt(b, _)) = a.base.map(|b| p.types.kind(b)) else {
            break;
        };
        if !matches!(p.def(*b), Def::Adt(b) if (slot as usize) < b.vtable.len()) {
            break;
        }
        at = *b;
    }
    at
}

/// Is it a function of std, or one velt_sema generates into a module of it (a `writeJson`)?
pub(super) fn is_std(name: &str) -> bool {
    (name.strip_prefix("<generated>/").unwrap_or(name))
        .starts_with(velt_common::std_modules::CANONICAL_PREFIX)
}

/// Whether a key in a map is a deleted one's (std/lang/map/gone.velt).
pub(super) const IS_GONE: &str = velt_common::std_item!(lang_map_gone, "isGone");
pub(super) const FLAT_MAP: &str = velt_common::std_item!(prelude_array_nested, "T[].flatMap");

/// The functions of std that lowering calls at places of its own choosing (a function's start and
/// its ways out, a loop's version), where no error can go anywhere; and the bytes C is given of a
/// `CString`, which is asked to be no proxy first (c_call.rs).
pub(super) const BARE_CALLS: &[&str] = &[
    crate::lower::epoch_sections::PIN,
    crate::lower::epoch_sections::UNPIN,
    crate::lower::tuple_view::VIEWS_LIVE,
    velt_common::std_hook!(view_cold),
    velt_common::std_hook!(ffi_c_string_bytes),
];

/// What the fields of `a` begin with.
pub(super) fn firsts(a: &hir::AdtDef) -> impl Iterator<Item = &hir::Expr> {
    (a.fields.iter().filter_map(|f| f.default.as_ref()))
        .chain(a.inherited_inits.iter().map(|i| &i.init))
}

impl Solver<'_, '_> {
    /// Is the closure `d`, `f`, of the type `t`, only ever called, by its constant's name? Not one that
    /// makes a promise, whose call may be put into the caller's own (async_fn/), nor one that has an
    /// entry for another form of call.
    pub(super) fn only_called(&self, d: DefId, f: &hir::FnDef, t: TyId) -> bool {
        let known = self.known.filter(|_| self.p.types.one_error.is_some());
        let plain = |t: TyId| {
            !texts::part(self.p, &self.p.types, t, &mut |_, k| {
                matches!(k, TyKind::Promise(..) | TyKind::Param(_) | TyKind::Op(..))
            })
        };
        !f.is_async
            && !f.is_generator
            && matches!(self.types.kind(t), TyKind::FnPtr { rest: false, .. })
            && !self.p.fn_wrappers.contains_key(&d)
            && plain(f.ret)
            && known.is_some_and(|k| k.known.only_called(d))
    }
}

/// Is the function `name` one of std's that handles no array but those in which a `Map`, a `Set`, a
/// record or an object's added keys are kept (std/prelude/map.velt, std/lang/hooks/record_shaped.velt,
/// extra_keys.velt)? std alone makes and fills them, so none is a view. `Map`'s constructor reads the entries it is given.
pub(super) fn arrays_are_stds_own(name: &str) -> bool {
    const FILES: [&str; 9] = [
        velt_common::std_module!(lang_map_live),
        velt_common::std_module!(lang_map_order),
        velt_common::std_module!(lang_map_spread),
        velt_common::std_module!(lang_map_table),
        velt_common::std_module!(lang_map_visit),
        velt_common::std_module!(lang_hooks_record_shaped),
        velt_common::std_module!(lang_hooks_extra_keys),
        velt_common::std_module!(lang_hooks_extra_names),
        velt_common::std_module!(lang_hooks_extra_into),
    ];
    let method = name.strip_prefix(velt_common::std_item!(prelude_map, "Map."));
    let file = name.split("::").next();
    method.is_some_and(|m| m != "constructor") || file.is_some_and(|f| FILES.contains(&f))
}
