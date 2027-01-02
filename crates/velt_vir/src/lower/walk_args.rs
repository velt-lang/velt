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

/// The methods that call what they are given first with the elements. They let go of nothing that
/// the array does not hold too.
const CALLS: &[&str] = &[
    velt_common::std_item!(prelude_array, "T[].every"),
    velt_common::std_item!(prelude_array, "T[].filter"),
    velt_common::std_item!(prelude_array, "T[].find"),
    velt_common::std_item!(prelude_array, "T[].findIndex"),
    velt_common::std_item!(prelude_array, "T[].findLast"),
    velt_common::std_item!(prelude_array, "T[].findLastIndex"),
    velt_common::std_item!(prelude_array, "T[].forEach"),
    velt_common::std_item!(prelude_array, "T[].map"),
    velt_common::std_item!(prelude_array, "T[].some"),
];

/// The methods that call nothing they are given, a function that is searched for included.
const WALKS: &[&str] = &[
    velt_common::std_item!(prelude_array, "T[].includes"),
    velt_common::std_item!(prelude_array, "T[].indexOf"),
    velt_common::std_item!(prelude_array, "T[].lastIndexOf"),
    velt_common::std_item!(prelude_array, "T[].slice"),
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
    /// What it calls is a closure written there that is quiet: one in a variable, a parameter or a
    /// field may do anything. The other arguments are what this function holds, or run no code.
    pub(in crate::lower) fn only_walks(&mut self, name: &str, args: &[hir::Expr]) -> bool {
        let calls = CALLS.contains(&name);
        if !(calls || WALKS.contains(&name)) || self.reads_may_run_code() {
            return false;
        }
        let mut values = &args[1..];
        if calls {
            let Some((callback, rest)) = values.split_first() else {
                return false;
            };
            if !matches!(&callback.kind, hir::ExprKind::Closure(d) if self.cx.quiet_as(*d, Quiet::Callback))
            {
                return false;
            }
            values = rest;
        }
        values.iter().all(|a| match &a.kind {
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
