//! `for...of` over a `Map` (or its `keys()`, `values()`, `entries()`) held in a place iterates
//! live, as in JS: entries added by the body are visited, deleted ones are not (#624). So does one
//! over a `Set` (velt/collections) or its `values()`, `keys()` or `entries()`, whose class declares
//! the same cursor methods over its map (the set itself as its `values()`: its iterator walks the
//! same cursor, but allocates), and one over a `MapIterator` or `SetIterator` held in a place,
//! through the iterator's own cursor (the loop moves the iterator, as a protocol loop would). Those methods return iterators that walk the map live too
//! (`MapIterator`, `SetIterator`); the loop walks the map without one. It is desugared into a
//! cursor walk over the map's entries (std/prelude/map.velt; "Live iteration" in
//! std/lang/map/layout.velt):
//!
//! ```text
//! {
//!   const <map@N> = m;                          // the map object, as JS holds it
//!   let <cursor@N> = <map@N>.[MAP_CURSOR]();        // a struct: no allocation
//!   label: while (<map@N>.[MAP_ADVANCE](<cursor@N>)) {
//!     kind pattern = <map@N>.[MAP_ENTRY_AT](<cursor@N>);   // [MAP_KEY_AT], [MAP_VALUE_AT]
//!     { body }
//!   }
//! }
//! ```
//!
//! `m` is evaluated once, at loop entry, into a hidden local referring to the same map: a body
//! that assigns another map to `m` goes on iterating the original one, as in JS. For a field
//! (`o.inner.m`) the hidden local holds a share of the map, which keeps it alive when the body
//! replaces the field through another reference to its object. A `const`
//! variable or `this` cannot be assigned, so there `<map@N>` is `m` itself: a second name for
//! a map that is still used can make the program count its maps. A source reached through an
//! element, a getter or a call (`ms[0]`, `g.m`, `get()!`) is read once into the hidden local
//! too, so the loop walks the live map JS iterates (#877); the body may change the map, since
//! nothing borrows it between steps. A source with an optional chain, a spread or a function
//! expression iterates the iterator `entries()`, `keys()` or `values()` returns (`loops.rs`), and
//! so does a loop over a `Map` or `Set` value while a class in the program overrides the method
//! the loop would call.
//!
//! A loop over a `const` iterator made by such a call on a map that cannot change
//! (`const it = m.keys(); for (const k of it)`, `m` a `const` variable, `this` or a module
//! `const`) walks that map directly too, as the call's loop does, but on the iterator's own
//! cursor, with the iterator's `[MAP_STEP]` minding its `done` (a body's `it.next()` moves the
//! same cursor; once done it stays done): the iterator's own walk costs two indirect calls a
//! value.
//!
//! ```text
//! {
//!   let <cursor@N> = it.[MAP_CURSOR]();                         // the iterator's cursor
//!   label: while (it.[MAP_STEP](m.[MAP_ADVANCE](<cursor@N>))) {
//!     kind pattern = m.[MAP_KEY_AT](<cursor@N>);
//!     { body }
//!   }
//! }
//! ```

use crate::hir::DefId;
use velt_syntax::ast;

use super::for_iter::ForOfParts;
use super::FnCx;
use crate::hir::{self, ExprKind as H};

impl FnCx<'_, '_> {
    /// Lower `for (p of iter)` as a live map loop when `iter` (checked: `it`) is a map place or
    /// a `keys()`, `values()` or `entries()` call on one. False (nothing done) otherwise.
    pub(super) fn for_of_map(
        &mut self,
        iter: &ast::Expr,
        it: &hir::Expr,
        p: ForOfParts<'_>,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        if let Some(held) = self.held_iter(iter, it) {
            let mut names = CursorLoop::new(p.span, &held.map, iter.span);
            names.held = held.hold;
            names.step = Some(iter);
            self.cursor_loop(&names, &p, held.read, out);
            return true;
        }
        let Some((recv, read, fixed)) = self.live_map_source(iter, it, p.body) else {
            return false;
        };
        let mut names = CursorLoop::new(p.span, recv, iter.span);
        names.held = !fixed;
        self.cursor_loop(&names, &p, read, out);
        true
    }

    /// The loop `names` describes, reading each value with `read`.
    fn cursor_loop(
        &mut self,
        names: &CursorLoop<'_>,
        p: &ForOfParts<'_>,
        read: &str,
        out: &mut Vec<hir::Stmt>,
    ) {
        let block = ast::Stmt {
            kind: ast::StmtKind::Block(names.desugar(&p, read)),
            span: p.span,
        };
        self.stmt(&block, out);
        if names.held {
            if let Some(hir::Stmt {
                kind: hir::StmtKind::Block(b),
                ..
            }) = out.last_mut()
            {
                if let Some(first) = b.stmts.first_mut() {
                    self.own_hold(first);
                }
            }
        }
    }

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
    fn held_iter(&self, iter: &ast::Expr, it: &hir::Expr) -> Option<HeldIter> {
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

    /// The hidden local of a loop over a field (`o.inner.m`) is bound by reference to it
    /// (`const_borrow`), but the body may replace the field through another name for its object
    /// (`inn.m = …`), which frees the map the loop walks: hold a share of the map instead.
    fn own_hold(&mut self, s: &mut hir::Stmt) {
        let hir::StmtKind::LetPat { pat, init } = &mut s.kind else {
            return;
        };
        let hir::PatKind::Binding(local, hir::UseMode::Borrow) = pat.kind else {
            return;
        };
        let (ty, span) = (init.ty, init.span);
        let place = std::mem::replace(init, self.error_expr(span));
        let kind = H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args: vec![place],
        };
        let init = self.mk(kind, ty, span);
        s.kind = hir::StmtKind::Let {
            local,
            init: Some(init),
        };
    }

    /// Does the map source `src` (checked: the map itself, or the receiver of a `keys()`,
    /// `values()` or `entries()` call) always name the same map while the loop `body` runs: a
    /// `const` variable, `this`, or (`set`: a loop over a set itself) a parameter that neither
    /// `body` nor a closure assigns, so the loop borrows it as a call of `[Symbol.iterator]` did?
    fn fixed_source(&self, src: &hir::Expr, body: &ast::Block, set: bool) -> bool {
        let H::Local(id, _) = &src.kind else {
            return false;
        };
        match self.local_kind(*id) {
            super::LocalKind::Const | super::LocalKind::Using | super::LocalKind::This => true,
            super::LocalKind::Param if set => {
                let name = &self.f.locals[id.0 as usize].name;
                let mut names = super::assigned::Assigned::default();
                for st in &body.stmts {
                    super::assigned::assigned_in_stmt(st, &mut names);
                }
                !names.contains_key(name.as_str()) && self.closure_assignment(*id).is_none()
            }
            _ => false,
        }
    }

    /// The map expression, the cursor method reading each value, and whether the map
    /// expression always names the same map ([`Self::fixed_source`]), when `iter` is one per
    /// the module docs.
    fn live_map_source<'e>(
        &mut self,
        iter: &'e ast::Expr,
        it: &hir::Expr,
        body: &ast::Block,
    ) -> Option<(&'e ast::Expr, &'static str, bool)> {
        // A subclass is another type (its own methods run), and while one in the program
        // overrides the method JS calls (`[Symbol.iterator]`, `keys`, `values`, `entries`), a
        // `Map` or `Set` value may be one of its instances: the loop calls the method then.
        if self.is_prelude_map(it.ty) && !self.overridden(it.ty, ast::SYMBOL_ITERATOR) {
            let fixed = self.fixed_source(it, body, false);
            return liftable(iter).then_some((iter, velt_common::std_key!(map_entry_at), fixed));
        }
        // A `Set` itself walks as its `values()` do: the same live walk as its iterator, without
        // the iterator, its cursor and its results.
        if self.is_std_set(it.ty) && !self.overridden(it.ty, ast::SYMBOL_ITERATOR) {
            let fixed = self.fixed_source(it, body, true);
            return liftable(iter).then_some((iter, velt_common::std_key!(map_key_at), fixed));
        }
        if let Some(found) = self.live_call_source(iter, it, body) {
            return Some(found);
        }
        // A `Map`'s or a `Set`'s iterator held in a place walks the map through its own cursor,
        // which the loop moves (std/prelude/map_iterator.velt).
        let lasting = [ast::SYMBOL_ITERATOR, "next"];
        if self.is_std_iterator(it.ty) && !lasting.iter().any(|m| self.overridden(it.ty, m)) {
            let fixed = self.fixed_source(it, body, false);
            return liftable(iter).then_some((iter, velt_common::std_key!(map_key_at), fixed));
        }
        None
    }

    /// [`Self::live_map_source`] of a `keys()`, `values()` or `entries()` call on a map or a set.
    fn live_call_source<'e>(
        &mut self,
        iter: &'e ast::Expr,
        it: &hir::Expr,
        body: &ast::Block,
    ) -> Option<(&'e ast::Expr, &'static str, bool)> {
        let ast::ExprKind::Call { callee, args, .. } = &iter.kind else {
            return None;
        };
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return None;
        };
        let H::Call { args: hargs, .. } = &it.kind else {
            return None;
        };
        let recv = hargs.first()?;
        // A `Set` (velt/collections) declares the cursor methods over its map, a set's
        // `values()` being its keys and `entries()` each one twice (std/collections/set.velt).
        let set = self.is_std_set(recv.ty);
        let read = match (prop.name.as_str(), set) {
            ("keys", _) | ("values", true) => velt_common::std_key!(map_key_at),
            ("values", false) => velt_common::std_key!(map_value_at),
            ("entries", _) => velt_common::std_key!(map_entry_at),
            _ => return None,
        };
        let live = args.is_empty()
            && liftable(object)
            && (set || self.is_prelude_map(recv.ty))
            && !self.overridden(recv.ty, &prop.name);
        let fixed = self.fixed_source(recv, body, false);
        live.then_some((&**object, read, fixed))
    }

    /// Does a class extending the class of `t` declare its own method `name`?
    pub(super) fn overridden(&self, t: hir::TyId, name: &str) -> bool {
        self.class_subclasses(t).is_some_and(|subs| {
            subs.iter().any(|&s| {
                self.cx
                    .adt(s)
                    .and_then(|a| a.methods.get(name))
                    .is_some_and(|m| !m.is_static)
            })
        })
    }
}

/// A held iterator a loop walks on its map directly (`FnCx::note_held_iter`).
#[derive(Clone)]
pub(crate) struct HeldIter {
    /// The map expression of the iterator's initializer (`m`), evaluated again at the loop.
    map: ast::Expr,
    /// What `map` names, checked again at the loop.
    names: MapName,
    /// The cursor method reading each value.
    read: &'static str,
    /// The loop holds the map in a hidden local (a module `const`, as a loop over it does).
    hold: bool,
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

/// Can `e` be moved into the hidden local's initializer, where it is checked again: variables,
/// `this`, literals, and fields (getters too), elements and calls (`ms[0]`, `g.m`, `f(x)!`) of
/// those, without optional chains, spreads or functions? Every other source iterates an array.
fn liftable(e: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    match &e.kind {
        E::Ident(_) | E::This | E::Lit(_) => true,
        E::Member {
            object,
            optional: false,
            ..
        } => liftable(object),
        E::Index {
            object,
            index,
            more,
            optional: false,
        } => liftable(object) && liftable(index) && more.iter().all(liftable),
        E::Call {
            callee,
            args,
            optional: false,
            ..
        } => liftable(callee) && args.iter().all(liftable),
        E::Paren(x) | E::NonNull(x) => liftable(x),
        _ => false,
    }
}

/// The synthesized pieces of one live map loop.
struct CursorLoop<'e> {
    cursor: String,
    /// The hidden local holding the map for the whole loop.
    hold: String,
    /// Whether the loop uses `hold` (otherwise the map expression itself).
    held: bool,
    /// A held iterator the loop walks on its map (module docs): its cursor is the iterator's,
    /// and each step goes through the iterator's `[MAP_STEP]`.
    step: Option<&'e ast::Expr>,
    map: &'e ast::Expr,
    /// The iterated expression: where the value reads point (a diagnostic about them is one
    /// about iterating the map).
    iter: velt_common::Span,
    span: velt_common::Span,
    /// Empty, at the `for` keyword (as `for_iter.rs`'s hidden locals).
    at: velt_common::Span,
}

impl<'e> CursorLoop<'e> {
    fn new(span: velt_common::Span, map: &'e ast::Expr, iter: velt_common::Span) -> Self {
        CursorLoop {
            cursor: format!("<cursor@{}>", span.lo),
            // velt_vir `FnLower::map_hold` recognizes the hidden map local by this name.
            hold: format!("<map@{}>", span.lo),
            held: true,
            step: None,
            map,
            iter,
            span,
            at: velt_common::Span::new(span.file, span.lo, span.lo),
        }
    }

    /// The block of the module docs; `read` is the cursor method giving each value.
    fn desugar(&self, p: &ForOfParts<'_>, read: &str) -> ast::Block {
        let start = match self.step {
            Some(it) => self.call(it.clone(), velt_common::std_key!(map_cursor), vec![]),
            None => self.on_map(velt_common::std_key!(map_cursor), vec![]),
        };
        let cursor = self.var(ast::VarKind::Let, self.ident_pat(&self.cursor), start);
        let value = ast::Expr {
            span: self.iter,
            ..self.on_map(read, vec![self.name()])
        };
        let bind = self.var(p.kind, p.pattern.clone(), value);
        let body = ast::Stmt {
            kind: ast::StmtKind::Block(p.body.clone()),
            span: p.body.span,
        };
        let mut cond = self.on_map(velt_common::std_key!(map_advance), vec![self.name()]);
        if let Some(it) = self.step {
            cond = self.call(it.clone(), velt_common::std_key!(map_step), vec![cond]);
        }
        let mut lp = self.stmt(ast::StmtKind::While {
            cond,
            body: self.block(vec![bind, body]),
        });
        if let Some(l) = p.label {
            lp = self.stmt(ast::StmtKind::Labeled {
                label: l.clone(),
                body: Box::new(lp),
            });
        }
        let mut stmts = vec![cursor, lp];
        if self.held {
            let hold = self.ident_pat(&self.hold);
            stmts.insert(0, self.var(ast::VarKind::Const, hold, self.map.clone()));
        }
        self.block(stmts)
    }

    /// `<map@N>.method(args)`.
    fn on_map(&self, method: &str, args: Vec<ast::Expr>) -> ast::Expr {
        let map = if self.held {
            self.expr(ast::ExprKind::Ident(self.ident(&self.hold)))
        } else {
            self.map.clone()
        };
        self.call(map, method, args)
    }

    /// `object.method(args)`.
    fn call(&self, object: ast::Expr, method: &str, args: Vec<ast::Expr>) -> ast::Expr {
        let callee = self.expr(ast::ExprKind::Member {
            object: Box::new(object),
            prop: self.ident(method),
            optional: false,
        });
        self.expr(ast::ExprKind::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args,
            optional: false,
        })
    }

    fn name(&self) -> ast::Expr {
        self.expr(ast::ExprKind::Ident(self.ident(&self.cursor)))
    }

    fn var(&self, kind: ast::VarKind, pattern: ast::Pattern, init: ast::Expr) -> ast::Stmt {
        self.stmt(ast::StmtKind::Var(ast::VarDecl {
            kind,
            pattern,
            ty: None,
            init: Some(init),
            span: self.at,
            c_const: false,
            c_global: None,
        }))
    }

    fn expr(&self, kind: ast::ExprKind) -> ast::Expr {
        ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span: self.at,
        }
    }

    fn stmt(&self, kind: ast::StmtKind) -> ast::Stmt {
        ast::Stmt {
            kind,
            span: self.at,
        }
    }

    fn block(&self, stmts: Vec<ast::Stmt>) -> ast::Block {
        ast::Block {
            stmts,
            span: self.span,
        }
    }

    fn ident(&self, name: &str) -> ast::Ident {
        ast::Ident {
            name: name.to_string(),
            span: self.at,
        }
    }

    fn ident_pat(&self, name: &str) -> ast::Pattern {
        ast::Pattern {
            id: ast::NodeId(u32::MAX),
            kind: ast::PatternKind::Ident(self.ident(name)),
            span: self.at,
        }
    }
}
