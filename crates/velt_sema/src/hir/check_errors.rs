//! Prototype (#5594, design B): the functions a run-time check's `TypeError` leaves.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::{Block, Callee, Def, Expr, ExprKind, Program, Stmt, StmtKind};
use crate::visit_ref::{self, Visit};

#[derive(Default)]
struct Facts {
    raises: bool,
    calls: Vec<u32>,
    /// Called in a `try` with a `catch`.
    tried: Vec<u32>,
    values: Vec<u32>,
}

struct Calls<'a>(&'a mut Vec<u32>);

impl Visit for Calls<'_> {
    fn expr(&mut self, e: &Expr) {
        if let ExprKind::Call {
            callee: Callee::Def(d, _),
            ..
        } = &e.kind
        {
            self.0.push(d.0);
        }
    }
}

impl Visit for Facts {
    fn stmt(&mut self, s: &Stmt) {
        if let StmtKind::Try {
            body,
            catch: Some(_),
            ..
        } = &s.kind
        {
            visit_ref::block(body, &mut Calls(&mut self.tried));
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Call {
                callee: Callee::Def(d, _),
                ..
            } => self.calls.push(d.0),
            ExprKind::Call {
                callee: Callee::Intrinsic(i),
                ..
            } => {
                self.raises |= format!("{i:?}").starts_with("Any");
            }
            ExprKind::FnRef(d, _) => self.values.push(d.0),
            _ => {}
        }
    }
}

fn facts(b: &Block) -> Facts {
    let mut f = Facts::default();
    visit_ref::block(b, &mut f);
    f
}

/// The functions (by the address of their definition) such an error leaves: reached by calls
/// from a `try` with a `catch`, and raising one or calling one that does.
pub fn check_carriers(p: &Program) -> FxHashSet<usize> {
    let mut all: FxHashMap<u32, Facts> = FxHashMap::default();
    for (i, d) in p.defs.iter().enumerate() {
        if let Def::Fn(f) = d {
            all.insert(i as u32, facts(&f.body.block));
        }
    }
    let values: FxHashSet<u32> = all
        .values()
        .flat_map(|f| f.values.iter().copied())
        .collect();
    let fits = |i: u32| {
        let Def::Fn(f) = &p.defs[i as usize] else {
            return false;
        };
        let plain = !f.is_async && !f.is_generator && f.captures.is_empty() && f.self_ty.is_none();
        plain && f.throws.is_none() && !f.name.starts_with("std/") && !values.contains(&i)
    };
    let mut raising: FxHashSet<u32> = (all.iter())
        .filter(|(i, f)| f.raises && fits(**i))
        .map(|(i, _)| *i)
        .collect();
    loop {
        let more: Vec<u32> = (all.iter())
            .filter(|(i, f)| {
                !raising.contains(i) && fits(**i) && f.calls.iter().any(|c| raising.contains(c))
            })
            .map(|(i, _)| *i)
            .collect();
        if more.is_empty() {
            break;
        }
        raising.extend(more);
    }
    let mut todo: Vec<u32> = all.values().flat_map(|f| f.tried.iter().copied()).collect();
    let mut reached = FxHashSet::default();
    while let Some(i) = todo.pop() {
        if raising.contains(&i) && reached.insert(i) {
            todo.extend(all[&i].calls.iter().copied());
        }
    }
    if std::env::var_os("VELT_PROTO_SHOW").is_some() {
        let mut names: Vec<&str> = (reached.iter())
            .filter_map(|&i| match &p.defs[i as usize] {
                Def::Fn(f) => Some(f.name.as_str()),
                _ => None,
            })
            .collect();
        names.sort_unstable();
        eprintln!("carriers: {}", names.join(" "));
    }
    (reached.iter())
        .filter_map(|&i| match &p.defs[i as usize] {
            Def::Fn(f) => Some(std::ptr::from_ref(f) as usize),
            _ => None,
        })
        .collect()
}
