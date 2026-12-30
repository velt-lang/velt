//! Nested functions and classes that use a variable of the function around them. They don't capture
//! (`collect::nested`; `nested_closures` has made closures of those that can be), so such a use is
//! refused where the name is looked up and found nowhere. But the module, an import or std may have
//! something of the name too, which the lookup finds, and the program computed with that. So the
//! uses are found by their scopes here, before any lookup, and all are refused.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use crate::to_rewrite::Look;
use crate::SourceModule;

/// What the nested declarations of a program use from around them.
#[derive(Clone, Default)]
pub(crate) struct TakenNames {
    /// Where: a lookup that finds nothing there says no more.
    pub(crate) at: FxHashSet<Span>,
    pub(crate) diags: Vec<Diagnostic>,
}

/// A use in a module: the name, where, and the nested declarations' names' places.
type Use = (String, Span, Vec<Span>);

/// The uses in `modules`, the program as rewritten. `looks`: what is in each. `kept`: the nested
/// functions already reported as a whole; `generic`: those that are written as generic arrows.
pub(crate) fn check(
    modules: &[SourceModule],
    looks: &[std::sync::Arc<Look>],
    kept: Option<&FxHashSet<Span>>,
    generic: Option<&FxHashSet<Span>>,
) -> TakenNames {
    let found = crate::kept_scans::each("taken_names", modules, |i, m| -> Vec<Use> {
        if m.is_std || !looks[i].nested_item {
            return vec![];
        }
        let taken = velt_syntax::scope::taken_from_around(&m.ast);
        (taken.into_iter())
            .map(|t| {
                let by = t.by.iter().map(|id| id.span).collect();
                (t.used.name.clone(), t.used.span, by)
            })
            .collect()
    });
    let mut out = TakenNames::default();
    for (name, at, by) in found.iter().flat_map(|uses| uses.iter()) {
        let is_in =
            |of: Option<&FxHashSet<Span>>| of.is_some_and(|s| by.iter().any(|b| s.contains(b)));
        if is_in(kept) || !out.at.insert(*at) {
            continue;
        }
        out.diags.push(refusal(name, *at, is_in(generic)));
    }
    out
}

/// `name`, a variable of an enclosing function, is used at `at` in a nested declaration (`generic`:
/// written as a generic arrow function).
pub(crate) fn refusal(name: &str, at: Span, generic: bool) -> Diagnostic {
    if generic {
        return Diagnostic::error(
            format!("`{name}` cannot be captured by a generic arrow function"),
            at,
        )
        .with_note("a local generic arrow function is a generic function nested in this one: it cannot use the local variables of enclosing functions")
        .with_note(format!("pass `{name}` as a parameter, or drop the type parameters to make it a closure"));
    }
    Diagnostic::error(
        format!("`{name}` cannot be captured by a nested function"),
        at,
    )
    .with_note("nested declarations cannot use the local variables of enclosing functions")
    .with_note("use an arrow function instead: `const f = (...) => { ... };`")
}
