//! Does an edit close a circle (`crate::kept_again`)? In `const made = mid(3)`, the body of `mid` is checked while
//! `made` is, and a build from nothing refuses one that reads `made`, or keeps the constant in the module state
//! when only a function value of its initializer does; a module `let` likewise. Functions that call each other and
//! write no result type need one in a build from nothing. Checked again alone, the edited body finds the
//! others done, so the reload looks for the way back itself and leaves such an edit to a whole check.
//!
//! Only what the edit names anew can close a circle: what was there is as the kept check had it.
//!
//! A constant that function values of its own initializer read is in the module state and typed by a trial
//! (`crate::body::self_typed`), which its check again repeats. Where the edited one and every constant on the
//! way were so before, and nothing that runs with its initializer leads back, another way round changes neither:
//! such an edit goes on.

use rustc_hash::FxHashSet;
use velt_syntax::ast;
use velt_syntax::visit::{walk_expr, walk_fn, Visit};

use crate::ctx::{Ctx, Item};
use crate::defs::{FnKind, FnSource};
use crate::hir::{Callee, DefId, Expr, ExprKind as E};
use crate::visit_ref::def_exprs;

/// The functions and module constants a definition's code names, as far as its check asks for them.
pub(crate) type Names = FxHashSet<DefId>;

/// What the code of `d` names.
pub(crate) fn names(cx: &Ctx, d: DefId) -> Names {
    let mut names = Names::default();
    let (init, any_call) = cx.global(d).map_or((false, false), |g| (true, g.mutable));
    add(cx, d, init, any_call, &mut names);
    add_written(cx, d, &mut names);
    names
}

/// Adds the module constants the source of `d` names: the check asks for the type of one in `typeof made`, of
/// which the checked code has only the text, or nothing where it is a type. (A local of the name counts as one,
/// which costs a whole check at most.)
fn add_written(cx: &Ctx, d: DefId, names: &mut Names) {
    struct Written<'a, 'm>(&'a Ctx<'m>, usize, &'a mut Names);
    impl Written<'_, '_> {
        fn def_of(&self, name: &str) -> Option<DefId> {
            match self.0.scopes[self.1].items.get(name) {
                Some(Item::Def(d)) => Some(*d),
                _ => None,
            }
        }

        /// The static field `name` of class `of` or of the nearest of its bases that has one.
        fn static_field(&self, of: &str, name: &str) -> Option<DefId> {
            let mut class = self.def_of(of)?;
            for _ in 0..64 {
                let a = self.0.adt(class)?;
                if let Some(&d) = a.statics.get(name) {
                    return Some(d);
                }
                class = self.0.class_of(a.base?)?.0;
            }
            None
        }
    }
    impl Visit<'_> for Written<'_, '_> {
        fn expr(&mut self, e: &ast::Expr) {
            let named = match &e.kind {
                ast::ExprKind::Ident(i) => self.def_of(&i.name),
                ast::ExprKind::Member { object, prop, .. } => match &object.kind {
                    ast::ExprKind::Ident(of) => self.static_field(&of.name, &prop.name),
                    _ => None,
                },
                _ => None,
            };
            self.2.extend(named.filter(|d| self.0.global(*d).is_some()));
        }

        fn ty(&mut self, t: &ast::TypeExpr) {
            let ast::TypeExprKind::Query(path) = &t.kind else {
                return;
            };
            let named = match &path[..] {
                [of, name, ..] => {
                    (self.static_field(&of.name, &name.name)).or(self.def_of(&of.name))
                }
                [name] => self.def_of(&name.name),
                [] => None,
            };
            self.2.extend(named.filter(|d| self.0.global(*d).is_some()));
        }
    }
    if let Some(g) = cx.global(d) {
        if let Some(init) = g.src.init {
            walk_expr(init, &mut Written(cx, g.module, names));
        }
    } else if let Some(f) = cx.try_fn(d) {
        if let Some(FnSource::Decl(decl)) = f.source.get() {
            walk_fn(decl, &mut Written(cx, f.module, names));
        }
    }
}

/// Adds what the code of `d` names. `init`: it is a constant's initializer or in one, whose arrows
/// (`value`) don't run with it: of what they call, only a result that isn't written is asked for. So of what a
/// module `let`'s calls, which may be any call.
fn add(cx: &Ctx, d: DefId, init: bool, value: bool, names: &mut Names) {
    let mut closures = vec![];
    def_exprs(cx, d, &mut |e: &Expr| match &e.kind {
        E::Global(g) => {
            names.insert(*g);
        }
        E::Call {
            callee: Callee::Def(f, _),
            ..
        } if !value || infers_result(cx, *f) => {
            names.insert(*f);
        }
        // Called by what it is given to, in the initializer too.
        E::FnRef(f, _) => {
            names.insert(*f);
        }
        E::Closure(c) => closures.push(*c),
        _ => {}
    });
    for c in closures {
        add(cx, c, init, init, names);
    }
}

/// Does a use of `f` need its body's check, for what it returns?
fn infers_result(cx: &Ctx, f: DefId) -> bool {
    cx.try_fn(f).is_some_and(|f| {
        f.kind != FnKind::Ctor
            && !matches!(f.source.get(), Some(FnSource::Decl(decl)) if decl.sig.ret.is_some())
    })
}

/// What a way from the edited code has gone through.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Way {
    /// A module constant, the edited one counted.
    constant: Option<DefId>,
    /// Nothing but functions whose result isn't written.
    inferred: bool,
    /// Every constant on it was in the module state before the edit.
    kept: bool,
}

/// Why a build from nothing may refuse the code of `d`, which named `before`: something it names anew leads back
/// to `d`. `stored`: was a constant in the module state before the edit?
pub(crate) fn leads_back(
    cx: &Ctx,
    d: DefId,
    before: &Names,
    stored: &dyn Fn(DefId) -> bool,
) -> Option<String> {
    let on = |way: Way, n: DefId| Way {
        constant: way.constant.or_else(|| cx.global(n).map(|_| n)),
        inferred: way.inferred && infers_result(cx, n),
        kept: way.kept && (cx.global(n).is_none() || stored(n)),
    };
    let none = Way {
        constant: None,
        inferred: true,
        kept: true,
    };
    // Does what runs with the initializer of `d` lead back to it? Asked once.
    let mut runs_back: Option<bool> = None;
    let own = on(none, d);
    // (A call of itself is seen by its own check.)
    let named = names(cx, d);
    let mut todo: Vec<(DefId, Way)> = (named.difference(before))
        .filter(|&&n| n != d || own.constant.is_some())
        .map(|&n| (n, on(own, n)))
        .collect();
    let mut seen: FxHashSet<(DefId, bool, bool, bool)> = FxHashSet::default();
    while let Some((at, way)) = todo.pop() {
        if at == d {
            // A constant that was in the module state, as all on this way: a way of function values more.
            if way.kept && cx.global(d).is_some() {
                let back = *runs_back.get_or_insert_with(|| runs_with(cx, d).contains(&d));
                if !back {
                    continue;
                }
            }
            if let Some(g) = way.constant.and_then(|c| cx.global(c)) {
                let name = &g.name;
                return Some(format!(
                    "with the edit the module variable `{name}` may depend on itself"
                ));
            }
            if way.inferred {
                return Some(
                    "the edit makes functions without a result type call each other".into(),
                );
            }
            continue;
        }
        // Std's code names none of the program's.
        if of_std(cx, at) || !seen.insert((at, way.constant.is_some(), way.inferred, way.kept)) {
            continue;
        }
        todo.extend(names(cx, at).into_iter().map(|n| (n, on(way, n))));
    }
    None
}

/// What runs when the initializer of constant `d` does, and what that names: the initializer without its
/// function values, the functions it calls or gives on with all of their code, and the initializers of the
/// constants those read, which are evaluated where they are read.
fn runs_with(cx: &Ctx, d: DefId) -> Names {
    let mut all = Names::default();
    let mut seen: FxHashSet<DefId> = FxHashSet::default();
    let mut todo = vec![d];
    while let Some(at) = todo.pop() {
        if !seen.insert(at) || of_std(cx, at) {
            continue;
        }
        let mut found = Names::default();
        match cx.global(at).is_some() {
            true => def_exprs(cx, at, &mut |e: &Expr| match &e.kind {
                E::Global(n) | E::FnRef(n, _) => {
                    found.insert(*n);
                }
                E::Call {
                    callee: Callee::Def(f, _),
                    ..
                } => {
                    found.insert(*f);
                }
                _ => {}
            }),
            false => add(cx, at, false, false, &mut found),
        }
        todo.extend(found.iter().copied());
        all.extend(found);
    }
    all
}

fn of_std(cx: &Ctx, d: DefId) -> bool {
    let module = match cx.global(d) {
        Some(g) => Some(g.module),
        None => cx.try_fn(d).map(|f| f.module),
    };
    module.is_none_or(|m| cx.modules[m].is_std)
}
