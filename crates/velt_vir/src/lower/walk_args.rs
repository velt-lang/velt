//! The methods of arrays that only walk the array they are called on, with callbacks that change
//! nothing: `handlers.filter((x) => x !== h)`, `this.items.findIndex((x) => x.id === id)`,
//! `rows.slice()`. Such a call runs no code that could replace or free the array, so it is lent
//! as a quiet callee's argument is (quiet.rs), and its count stays what it was: 1 where the
//! variable or field it is read from is its only holder, which spares a share of each element too. So is
//! a map or a set at each step of a loop over it.

use velt_sema::hir;

use super::Quiet;
use crate::lower::sequence::Later;
use crate::lower::stabilize::Stabilize;
use crate::lower::FnLower;

/// The methods: they read the array, call what they are given, and let go of nothing that the
/// array does not hold too.
const WALKS: &[&str] = &[
    velt_common::std_item!(prelude_array, "T[].every"),
    velt_common::std_item!(prelude_array, "T[].filter"),
    velt_common::std_item!(prelude_array, "T[].find"),
    velt_common::std_item!(prelude_array, "T[].findIndex"),
    velt_common::std_item!(prelude_array, "T[].findLast"),
    velt_common::std_item!(prelude_array, "T[].findLastIndex"),
    velt_common::std_item!(prelude_array, "T[].forEach"),
    velt_common::std_item!(prelude_array, "T[].includes"),
    velt_common::std_item!(prelude_array, "T[].indexOf"),
    velt_common::std_item!(prelude_array, "T[].lastIndexOf"),
    velt_common::std_item!(prelude_array, "T[].map"),
    velt_common::std_item!(prelude_array, "T[].slice"),
    velt_common::std_item!(prelude_array, "T[].some"),
    MAP_STEP,
    SET_STEP,
];

/// The step of a loop over a `Map` or a `Set`: it reads where the next entry is, and writes its cursor.
const MAP_STEP: &str = concat!(
    velt_common::std_item!(prelude_map, "Map."),
    velt_common::std_key!(map_advance)
);
const SET_STEP: &str = concat!(
    velt_common::std_item!(collections_set, "Set."),
    velt_common::std_key!(map_advance)
);

impl FnLower<'_, '_> {
    /// Does a call of the function `name` with `args` only walk its first argument (module docs)?
    /// The others are closures written there that are quiet, and what this function holds.
    pub(in crate::lower) fn only_walks(&mut self, name: &str, args: &[hir::Expr]) -> bool {
        WALKS.contains(&name)
            && !self.reads_may_run_code()
            && args[1..].iter().all(|a| match &a.kind {
                hir::ExprKind::Closure(d) => self.cx.quiet_as(*d, Quiet::Callback),
                hir::ExprKind::Lit(_) => true,
                hir::ExprKind::Local(l, _) => !self.info[l.0 as usize].in_cell,
                _ => !self.needs_drop(a.ty) && self.runs_no_code(a),
            })
    }

    /// What the operands after each of `args` may do, in a call whose borrows are kept as `how` says.
    /// The callbacks of one that only walks are made there, and do nothing when they run.
    pub(in crate::lower) fn later_args(
        &mut self,
        args: &[hir::Expr],
        how: Stabilize,
    ) -> Vec<Later> {
        match how {
            Stabilize::Walks => vec![Later::default(); args.len()],
            _ => self.later_each(args),
        }
    }
}
