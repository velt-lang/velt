//! What a program may put in the place of a unit's own code (`crate::units`). The bodies of a unit are
//! checked before any program is known, and a program's class may extend one of the unit's: a call of
//! an overridden method then runs the program's (`units::std_calls`). It may replace what the caller
//! holds a value in, and keep what it is given, so where a pass asks what a callee does, such a method
//! is none it knows, as a function value isn't.

use std::rc::Rc;

use rustc_hash::FxHashSet;

use velt_common::std_modules::importable;
use velt_common::Span;
use velt_syntax::ast::{ItemKind, TypeExprKind};

use crate::collect::exports::{all_exports, exported_namespaces};
use crate::ctx::{Ctx, Item};
use crate::defs::FnKind;
use crate::hir::{AdtKind, Callee, DefId};
use crate::source_module::SourceModule;
use crate::units::Stage;

/// In the check of a unit: is `d` a method, a getter or a setter that a program's class may override?
pub(crate) fn may_override(cx: &Ctx, d: DefId) -> bool {
    if cx.units_stage != Stage::Std {
        return false;
    }
    let Some(f) = cx.try_fn(d) else {
        return false;
    };
    // Overriding one whose errors depend on a type parameter (a callback's) is refused
    // (`throws::groups`).
    let one_error = || {
        let of = f.declared_throws.as_ref().and_then(|t| t.ty);
        of.is_none_or(|t| !cx.mentions_params(t))
    };
    // One named by a symbol only where a program can name that: not by a constant std keeps to
    // itself, but `Error`'s message, which a `get message()` overrides.
    let nameable = || {
        let Some(at) = f.name.find('\u{FFFF}') else {
            return true;
        };
        let key = &f.name[at..];
        match cx.symbol_keys.constant(key) {
            Some(d) => key == crate::error_message::KEY || may_extend(cx, d),
            None => true,
        }
    };
    let of = || f.owner.is_some_and(|o| may_extend(cx, o));
    f.kind == FnKind::Method
        && f.this.is_some()
        && !f.is_private
        && one_error()
        && nameable()
        && of()
}

/// Is the code at `at` std's own, whose authors are told what no program could make right (a table given
/// to an overridable method)? Not a package's checked with std: its whole check has no such error where
/// no class overrides the method, so its user is never told of one.
pub(crate) fn std_wrote(cx: &Ctx, at: Span) -> bool {
    (cx.modules.iter()).any(|m| m.is_std && m.file == at.file)
}

/// In the check of a unit: may a program's class extend class `d`, or one that extends it? Or, of a
/// constant, may a program name it?
pub(crate) fn may_extend(cx: &Ctx, d: DefId) -> bool {
    if cx.units_stage != Stage::Std {
        return false;
    }
    let known = cx.export_memo.borrow().extendable.clone();
    let classes = known.unwrap_or_else(|| {
        let found = Rc::new(extendable(cx));
        cx.export_memo.borrow_mut().extendable = Some(found.clone());
        found
    });
    classes.contains(&d)
}

/// The classes of a unit that a program can name, and so extend, and those they extend, whose methods
/// it inherits: what the prelude and std's modules export (`std_modules::importable`), and every module
/// of a package, whose public ones aren't known here.
fn extendable(cx: &Ctx) -> FxHashSet<DefId> {
    let mut named: Vec<Item> = cx.prelude.values().copied().collect();
    let paths: Vec<&str> = cx.modules.iter().map(|m| m.path.as_str()).collect();
    for (m, module) in cx.modules.iter().enumerate() {
        let public = !module.is_std || public_std(module, &paths);
        if public {
            named.extend(all_exports(cx, m).iter().map(|(_, i)| *i));
            for (_, of) in exported_namespaces(cx, m) {
                named.extend(all_exports(cx, of).iter().map(|(_, i)| *i));
            }
        }
    }
    let mut out = FxHashSet::default();
    for item in named {
        let mut class = named_def(cx, item);
        out.extend(class.filter(|d| cx.global(*d).is_some()));
        while let Some(d) = class {
            let Some(a) = cx.adt(d).filter(|a| a.kind == AdtKind::Class) else {
                break;
            };
            if !out.insert(d) {
                break;
            }
            class = a.base.and_then(|b| cx.class_of(b)).map(|(b, _)| b);
        }
    }
    out
}

/// May a program import std's module `module`, one of `paths`? Its path doesn't say whether it is a
/// folder's `index.velt`: one that others lie below or that only passes on what others export is, and
/// so is one in no module's folder.
fn public_std(module: &SourceModule, paths: &[&str]) -> bool {
    let rel = module.path.strip_prefix("std/").unwrap_or(&module.path);
    if rel.starts_with("prelude/") {
        return true;
    }
    if !importable(&format!("{rel}/index.velt")) {
        return false;
    }
    let below = |a: &str, b: &str| b.strip_prefix(a).is_some_and(|r| r.starts_with('/'));
    paths.iter().any(|p| below(&module.path, p))
        || (module.ast.items.iter()).all(|i| matches!(i.kind, ItemKind::Import(_)))
        || !paths.iter().any(|p| below(p, &module.path))
}

/// The definition `item` is, or names as an alias (`class A extends Alias`).
fn named_def(cx: &Ctx, mut item: Item) -> Option<DefId> {
    for _ in 0..16 {
        let a = match item {
            Item::Def(d) => return Some(d),
            Item::Alias(a) => cx.aliases.get(a as usize)?,
        };
        let TypeExprKind::Named { path, .. } = &a.decl.ty.kind else {
            return None;
        };
        let name: Vec<&str> = path.iter().map(|p| p.name.as_str()).collect();
        item = cx.lookup_item(a.module, &name.join("."))?;
    }
    None
}

/// In the check of a unit: may `d`, or the function it is a closure of, have another body in a program
/// than the one here (`units::glue::may_check_again`)? It may run the program's code then
/// (`Object.entries` of a proxy), and those that call it are not checked again for that.
pub(crate) fn may_be_another(cx: &Ctx, mut d: DefId) -> bool {
    if cx.units_stage != Stage::Std {
        return false;
    }
    while let Some(&outer) = cx.kept_fns.parents.get(&d) {
        d = outer;
    }
    crate::units::glue::may_check_again(cx, d)
}

/// In the check of a unit: may a call of `callee` run a method that a program writes: an override, or
/// its implementation of an interface?
pub(super) fn may_run_program(cx: &Ctx, callee: &Callee) -> bool {
    match callee {
        Callee::Def(d, _) => may_override(cx, *d),
        Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
            cx.units_stage == Stage::Std
        }
        Callee::Indirect(_) | Callee::Intrinsic(_) => false,
    }
}
