//! Which of the source rewrites have something to do in a module, found by one walk over it.
//!
//! Most programs give most rewrites nothing to do, and each finds that out by reading every
//! expression. [`Looks::of`] reads a module once for all of them. Its answer is "maybe": it is
//! never no where a rewrite would change or report something, and a rewrite told yes looks itself.
//! A test asks both ways of every program in tests/golden.
//! A module that a rewrite changed is another tree, which is walked again when it is asked of.

use std::cell::RefCell;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I, StmtKind as S, TypeExprKind as T};
use velt_syntax::visit::{self, Visit};

use crate::SourceModule;

/// What was found in one module. `false` is certain.
#[derive(Default)]
pub(crate) struct Look {
    /// A function expression that uses its own name (`own_names`).
    pub own_name: bool,
    /// An assignment or update whose target is asserted (`asserted_targets`).
    pub asserted_target: bool,
    /// A signature without a body that has a parameter initializer (`call_sigs::check`).
    pub bodiless_default: bool,
    /// A constant that may be a function, by what it is given (`generic_arrows`).
    pub fn_constant: bool,
    /// The types that constants name, which may be generic function types (`generic_arrows`).
    pub constant_types: Vec<String>,
    /// `globalThis` or `global` (`global_this`).
    pub global_this: bool,
    /// An accessor or a hidden property that is defined by a call (`defined_accessors`).
    pub accessor: bool,
    /// A property that is defined by a call, or has a computed key (`defined_props`).
    pub defined_prop: bool,
    /// A field's initializer that uses `this` (`init_this`).
    pub init_this: bool,
    /// An arrow that assigns its parameter (`param_copies`).
    pub assigned_param: bool,
    /// A function declared in a body (`nested_closures`).
    pub nested_fn: bool,
    /// A constant that is a function naming itself (`nested_closures`).
    pub self_const: bool,
    /// A function, class, enum or interface declared in a body (`taken_names`).
    pub nested_item: bool,
}

/// The [`Look`]s of one check's rewrites, by syntax tree.
#[derive(Default)]
pub(crate) struct Looks {
    /// By the tree's address, which the entry keeps from being another's.
    found: RefCell<FxHashMap<*const ast::Module, Looked>>,
    /// Say yes to everything, so that each rewrite looks itself.
    #[cfg(test)]
    everywhere: bool,
}

/// A tree, and what is in it.
type Looked = (Arc<ast::Module>, Arc<Look>);

impl Looks {
    /// What is in each of `modules`, for the rewrite `asker` (a name of its own, by which a kept
    /// check's reload finds the answers again: `crate::kept_scans`).
    pub(crate) fn of(&self, asker: &'static str, modules: &[SourceModule]) -> Vec<Arc<Look>> {
        #[cfg(test)]
        if self.everywhere {
            return modules.iter().map(|_| Arc::new(tests::all())).collect();
        }
        let mut found = self.found.borrow_mut();
        let new: Vec<_> = (modules.iter().enumerate())
            .filter(|(_, m)| !found.contains_key(&Arc::as_ptr(&m.ast)))
            .map(|(i, m)| (i, m, ()))
            .collect();
        let looks = crate::kept_scans::map(asker, &new, |(_, m, ())| look(&m.ast));
        for ((_, m, ()), l) in new.iter().zip(looks) {
            found.insert(Arc::as_ptr(&m.ast), (m.ast.clone(), l));
        }
        (modules.iter())
            .map(|m| found[&Arc::as_ptr(&m.ast)].1.clone())
            .collect()
    }
}

fn look(m: &ast::Module) -> Look {
    let mut f = Finds::default();
    visit::walk_module(m, &mut f);
    f.look.constant_types = f.types.into_iter().map(str::to_string).collect();
    f.look
}

#[derive(Default)]
struct Finds<'a> {
    look: Look,
    types: FxHashSet<&'a str>,
}

impl<'a> Finds<'a> {
    fn sig(&mut self, s: &ast::FnSig) {
        // An optional parameter's default is the `undefined` that the parser gives it.
        let given = |p: &ast::Param| p.default.is_some() && !p.optional && !p.rest;
        self.look.bodiless_default |= s.params.iter().any(given);
    }
}

/// Also visits the defaults in patterns and of arrows' parameters, which the walk leaves out and
/// some rewrites read.
impl<'a> Visit<'a> for Finds<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            I::Class(t) => {
                self.look.init_this |= t.fields.iter().any(crate::init_this::moves);
                (t.methods.iter().filter(|m| m.is_abstract)).for_each(|m| self.sig(&m.decl.sig));
            }
            I::Interface(i) => {
                i.call_sigs.iter().for_each(|s| self.sig(&s.sig));
                (i.methods.iter().filter(|m| m.body.is_none())).for_each(|m| self.sig(&m.sig));
            }
            I::ExternFn(sig) => self.sig(sig),
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, _body: &'a ast::Block) {
        for p in sig.params.iter().filter_map(|p| p.pattern.as_ref()) {
            visit::walk_pattern(p, self);
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            S::Item(i) => {
                self.look.nested_fn |= matches!(i.kind, I::Function(_));
                self.look.nested_item |= !matches!(i.kind, I::TypeAlias(_));
            }
            S::ForOf { pattern, .. } => visit::walk_pattern(pattern, self),
            S::Try {
                catch: Some((Some(p), _)),
                ..
            } => visit::walk_pattern(p, self),
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        visit::walk_pattern(&v.pattern, self);
        if v.kind == ast::VarKind::Const {
            let init = v.init.as_ref().map(|e| &e.kind);
            self.look.fn_constant |= matches!(init, Some(E::Arrow { .. } | E::Function(_)))
                || matches!(&v.ty, Some(t) if matches!(t.kind, T::GenericFunction { .. }));
            self.types.extend(crate::generic_arrows::named_by(v));
            self.look.self_const = self.look.self_const || crate::nested_closures::names_itself(v);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Ident(id) => {
                self.look.global_this |= crate::global_this::names_global(&id.name);
            }
            E::Assign { target, op, .. } => {
                self.look.asserted_target |= crate::asserted_targets::unasserted(target).1;
                self.look.defined_prop |= op.is_none() && matches!(target.kind, E::Index { .. });
            }
            E::Update { target, .. } => {
                self.look.asserted_target |= crate::asserted_targets::unasserted(target).1;
            }
            E::Call { callee, .. } => {
                if let E::Member { prop, .. } = &callee.kind {
                    if matches!(prop.name.as_str(), "defineProperty" | "defineProperties") {
                        self.look.defined_prop = true;
                        self.look.accessor |= crate::defined_accessors::defines_accessor(e);
                    }
                }
            }
            E::Object(props) => {
                self.look.defined_prop |= props.iter().any(
                    |p| matches!(p, ast::ObjectProp::KeyValue(k, _) if k.name.starts_with('[')),
                );
            }
            E::Function(f) => {
                self.look.own_name =
                    self.look.own_name || velt_syntax::scope::own_name_of(f).is_some();
            }
            E::Arrow { params, .. } => {
                for p in params {
                    if let Some(d) = &p.default {
                        visit::walk_expr(d, self);
                    }
                    if let Some(p) = &p.pattern {
                        visit::walk_pattern(p, self);
                    }
                }
                self.look.assigned_param =
                    self.look.assigned_param || crate::param_copies::assigns_param(e);
            }
            _ => {}
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        if let T::Callable { sigs, .. } = &t.kind {
            sigs.iter().for_each(|s| self.sig(&s.sig));
        }
    }
}

#[cfg(test)]
#[path = "to_rewrite_tests.rs"]
pub(crate) mod tests;
