//! The held iterators a `for...of` walks on their map directly (`for_map.rs` module docs):
//! `const it = m.keys()` (`values()`, `entries()`, a set's) on a map that always names the same
//! map, recorded where it is declared, and read by the loop over `it`.

use rustc_hash::FxHashSet;
use velt_syntax::ast;
use velt_syntax::visit::{walk_block, Visit};

use super::FnCx;
use crate::hir::{self, DefId, ExprKind as H};

impl FnCx<'_, '_> {
    /// Records `const local = init` (`h` checked) as a held iterator a loop can walk on its map
    /// directly (module docs): a `keys()`, `values()` or `entries()` call without arguments on a
    /// prelude `Map` or a std `Set` named by a `const` variable, `this` or a module `const`,
    /// while no class in the program overrides the method.
    pub(super) fn note_held_iter(&mut self, local: hir::LocalId, init: &ast::Expr, h: &hir::Expr) {
        if !self.is_std_iterator(h.ty) {
            return;
        }
        let ast::ExprKind::Call {
            callee,
            args,
            optional: false,
            ..
        } = &init.kind
        else {
            return;
        };
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return;
        };
        let H::Call { args: hargs, .. } = &h.kind else {
            return;
        };
        let Some(recv) = hargs.first() else {
            return;
        };
        let set = self.is_std_set(recv.ty);
        if !args.is_empty() || !(set || self.is_prelude_map(recv.ty)) {
            return;
        }
        if self.overridden(recv.ty, &prop.name) {
            return;
        }
        let read = match (prop.name.as_str(), set) {
            ("keys", _) | ("values", true) => velt_common::std_key!(map_key_at),
            ("values", false) => velt_common::std_key!(map_value_at),
            ("entries", _) => velt_common::std_key!(map_entry_at),
            _ => return,
        };
        let Some(names) = self.fixed_map_name(object, recv) else {
            return;
        };
        let held = HeldIter {
            map: (**object).clone(),
            names,
            read,
            hold: matches!(names, MapName::Global(_)),
        };
        self.f.held_iters.insert(local, held);
    }

    /// What the map expression `object` (checked: `recv`) of a held iterator's initializer names
    /// when that is always the same map: a `const` variable, `this`, a module `const` the
    /// module state keeps.
    fn fixed_map_name(&mut self, object: &ast::Expr, recv: &hir::Expr) -> Option<MapName> {
        let recv = peel(recv);
        match (&object.kind, &recv.kind) {
            (ast::ExprKind::Ident(_), H::Local(id, _)) => matches!(
                self.local_kind(*id),
                super::LocalKind::Const | super::LocalKind::Using
            )
            .then_some(MapName::Local(*id)),
            (ast::ExprKind::This, H::Local(id, _)) => {
                (self.local_kind(*id) == super::LocalKind::This).then_some(MapName::This)
            }
            (ast::ExprKind::Ident(_), H::Global(d)) => {
                let (stored, mutable) = self.cx.global(*d).map(|g| (g.stored, g.mutable))?;
                let kept = stored || crate::kept_consts::keep(self.cx, *d);
                (!mutable && kept).then_some(MapName::Global(*d))
            }
            _ => None,
        }
    }

    /// The held iterator (`note_held_iter`) a loop over `iter` (checked: `it`) walks on its map,
    /// when `iter` names one and its map expression still names the same map here.
    pub(super) fn held_iter(&self, iter: &ast::Expr, it: &hir::Expr) -> Option<HeldIter> {
        let ast::ExprKind::Ident(_) = &iter.kind else {
            return None;
        };
        let H::Local(id, _) = &peel(it).kind else {
            return None;
        };
        let held = self.f.held_iters.get(id)?;
        let lasting = [ast::SYMBOL_ITERATOR, "next"];
        if !self.is_std_iterator(it.ty) || lasting.iter().any(|m| self.overridden(it.ty, m)) {
            return None;
        }
        // An inner declaration may shadow the map's name between the two.
        let here = match &held.map.kind {
            ast::ExprKind::Ident(n) => self.declared_local(&n.name),
            _ => None,
        };
        let same = match held.names {
            MapName::Local(l) => here == Some(l),
            MapName::This => true,
            MapName::Global(_) => here.is_none(),
        };
        same.then(|| held.clone())
    }
}

/// A held iterator a loop walks on its map directly (`FnCx::note_held_iter`).
#[derive(Clone)]
pub(crate) struct HeldIter {
    /// The map expression of the iterator's initializer (`m`), evaluated again at the loop.
    pub(super) map: ast::Expr,
    /// What `map` names, checked again at the loop.
    names: MapName,
    /// The cursor method reading each value.
    pub(super) read: &'static str,
    /// The loop holds the map in a hidden local (a module `const`, as a loop over it does).
    pub(super) hold: bool,
}

/// What a held iterator's map expression names.
#[derive(Clone, Copy, PartialEq)]
enum MapName {
    Local(hir::LocalId),
    This,
    Global(DefId),
}

/// `e` without the shares wrapped around a place.
fn peel(e: &hir::Expr) -> &hir::Expr {
    match &e.kind {
        H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args,
        } if args.len() == 1 => peel(&args[0]),
        _ => e,
    }
}

/// The span of the source of the one loop that reads the iterator `v` declares when nothing else
/// in its block (`stmts`, closures included) names it: `const it = m.keys(); for (const k of it)`.
/// Such a loop walks the map from its start on a cursor of its own, as a loop over `m.keys()`
/// does: nothing else sees the iterator move.
pub(super) fn loop_only_source(v: &ast::VarDecl, stmts: &[ast::Stmt]) -> Option<velt_common::Span> {
    let ast::PatternKind::Ident(name) = &v.pattern.kind else {
        return None;
    };
    let ast::ExprKind::Call { callee, .. } = &v.init.as_ref()?.kind else {
        return None;
    };
    let ast::ExprKind::Member { prop, .. } = &callee.kind else {
        return None;
    };
    if v.kind != ast::VarKind::Const || !matches!(prop.name.as_str(), "keys" | "values" | "entries")
    {
        return None;
    }
    struct Uses<'n> {
        name: &'n str,
        uses: Vec<velt_common::Span>,
        sources: FxHashSet<velt_common::Span>,
    }
    impl<'a> Visit<'a> for Uses<'_> {
        fn stmt(&mut self, s: &'a ast::Stmt) {
            if let ast::StmtKind::ForOf { iter, .. } = &s.kind {
                if matches!(&iter.kind, ast::ExprKind::Ident(i) if i.name == self.name) {
                    self.sources.insert(iter.span);
                }
            }
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            if matches!(&e.kind, ast::ExprKind::Ident(i) if i.name == self.name) {
                self.uses.push(e.span);
            }
        }
    }
    let block = ast::Block {
        stmts: stmts.to_vec(),
        span: velt_common::Span::new(v.span.file, v.span.lo, v.span.lo),
    };
    let mut u = Uses {
        name: &name.name,
        uses: vec![],
        sources: FxHashSet::default(),
    };
    walk_block(&block, &mut u);
    match u.uses[..] {
        [one] if u.sources.contains(&one) => Some(one),
        _ => None,
    }
}
