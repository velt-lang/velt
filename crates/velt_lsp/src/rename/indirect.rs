//! A key such as '[K]' can be recorded as the member whose name it gives,
//! or not at all. An expanded type alias or a type argument can also go
//! before the checker visits its names. Take the written use only when
//! the syntax resolves it to one declaration. The same resolution must hold
//! after the edit, in addition to the checks on the compiler's references.

use super::same::Resolved;
use super::{Analysis, DefKind, DefRef, Renamed};
use crate::names::{Names, Place, Role, What};
use velt_common::Span;

fn uses(names: &Names) -> impl Iterator<Item = (Span, Role, Place)> + '_ {
    let values = names.values.iter().map(|&s| (s, Role::Own));
    let types = names
        .type_ends
        .iter()
        .filter_map(|(&(_, role), &s)| (role == Role::Type).then_some((s, role)));
    values.chain(types).filter_map(|(s, role)| {
        let What::Declared(ds) = names.at.get(&(s.lo, role))? else {
            return None;
        };
        let &[place] = ds.as_slice() else { return None };
        Some((s, role, place))
    })
}

fn fits(role: Role, def: &DefRef) -> bool {
    match role {
        Role::Type => matches!(def.kind, DefKind::TypeAlias | DefKind::Interface),
        Role::Own => matches!(
            def.kind,
            DefKind::Enum
                | DefKind::Constant
                | DefKind::Local
                | DefKind::Parameter
                | DefKind::Function
        ),
        Role::Outer => false,
    }
}

/// From a use back to the declaration, where the cursor names no
/// renamable value in the check.
pub(super) fn at(a: &Analysis, before: &Resolved, offset: u32) -> Option<DefRef> {
    let names = before.get(&a.root)?;
    if let Some(&(name, binding)) = names
        .expressions
        .iter()
        .find(|(s, _)| s.lo <= offset && offset <= s.hi)
    {
        if name != binding {
            return a.ide.as_ref()?.def_of(binding);
        }
        return Some(DefRef {
            name: a.snippet(name).to_owned(),
            kind: DefKind::Local,
            module: a.root,
            span: name,
            detail: String::new(),
        });
    }
    let (_, role, (module, lo)) = uses(names).find(|(s, _, _)| s.lo <= offset && offset <= s.hi)?;
    let file = a.modules.get(module)?.file;
    let mut defs = a
        .ide
        .as_ref()?
        .names_in(file)
        .filter(|(at, d)| at.lo == lo && *at == d.span && fits(role, d));
    let (_, first) = defs.next()?;
    defs.all(|(_, d)| d.same_def(first)).then(|| first.clone())
}

pub(super) fn add(r: &mut Renamed<'_>, before: &Resolved) {
    for names in before.values() {
        for &(name, binding) in &names.expressions {
            if r.def.span == binding {
                r.refs.push(name);
            }
        }
        for (span, role, place) in uses(names) {
            if place == (r.def.module, r.def.span.lo) && fits(role, &r.def) {
                r.refs.push(span);
            }
        }
    }
    r.refs.sort_by_key(|s| (s.file, s.lo, s.hi));
    r.refs.dedup();
}
