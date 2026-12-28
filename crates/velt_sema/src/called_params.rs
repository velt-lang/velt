//! The parameters a function of the program does nothing with but call them (`function pick(f:
//! Cmp, a: number) { return f(a, 1); }`): it can't tell which function object it was given, so a
//! module constant whose member is passed there may be evaluated at the use (`body/expr/per_use.rs`,
//! #6832).
//!
//! By the source: a parameter whose name is written in the body, or in another parameter's default,
//! only where it is called. Not one of a function that reads `arguments` or makes a JSX element,
//! nor a method's where a class extends one of the method's class's name: that may override it.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;

impl Ctx<'_> {
    /// Is the parameter declared at `param` only called (module docs)?
    pub(crate) fn only_called(&mut self, param: Span) -> bool {
        // std's stage of a check by units: the program isn't there yet, and std's constants aren't kept.
        if self.units_stage == crate::units::Stage::Std {
            return false;
        }
        if self.for_fns.called.is_none() {
            self.for_fns.called = Some((*self.source_facts().only_called).clone());
        }
        self.for_fns.asked.insert(param);
        (self.for_fns.called.as_ref()).is_some_and(|all| all.contains(&param))
    }
}

/// What the program's source has of them (`crate::source_facts`).
#[derive(Default)]
pub(crate) struct Functions<'a> {
    /// The functions' parameters.
    only_called: FxHashSet<Span>,
    /// Those of the methods of each class, by its name.
    methods: Vec<(&'a str, Vec<Span>)>,
    /// The names of the classes that others extend, those they are imported under too.
    extended: FxHashSet<&'a str>,
}

impl Functions<'_> {
    /// Where the parameters are declared that are only called (module docs).
    pub(crate) fn only_called(self) -> FxHashSet<Span> {
        let methods = (self.methods.into_iter()).filter(|(c, _)| !self.extended.contains(c));
        let mut all = self.only_called;
        all.extend(methods.flat_map(|(_, params)| params));
        all
    }
}

/// [`Functions`] of one module, kept (`crate::source_answers`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModuleParams {
    only_called: FxHashSet<Span>,
    methods: Vec<(String, Vec<Span>)>,
    extended: FxHashSet<String>,
}

impl ModuleParams {
    pub(crate) fn of(m: &ast::Module) -> ModuleParams {
        let mut found = Functions::default();
        visit::walk_module(m, &mut found);
        let methods = found.methods.into_iter();
        ModuleParams {
            only_called: found.only_called,
            methods: methods.map(|(c, ps)| (c.to_string(), ps)).collect(),
            extended: found.extended.into_iter().map(str::to_string).collect(),
        }
    }

    /// Where the parameters are declared that are only called, in a program of these modules.
    pub(crate) fn of_all<'a>(all: impl Iterator<Item = &'a ModuleParams>) -> FxHashSet<Span> {
        let mut found = Functions::default();
        for m in all {
            found.only_called.extend(&m.only_called);
            let methods = m.methods.iter().map(|(c, ps)| (c.as_str(), ps.clone()));
            found.methods.extend(methods);
            found.extended.extend(m.extended.iter().map(String::as_str));
        }
        found.only_called()
    }
}

impl<'a> Visit<'a> for Functions<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            ast::ItemKind::Function(f) => self.only_called.extend(only_called_of(f)),
            ast::ItemKind::Class(c) => {
                if let Some(ast::TypeExprKind::Named { path, .. }) =
                    c.extends.as_ref().map(|t| &t.kind)
                {
                    self.extended.extend(path.last().map(|n| n.name.as_str()));
                }
                let concrete = c.methods.iter().filter(|m| !m.is_abstract);
                let params = concrete.flat_map(|m| only_called_of(&m.decl)).collect();
                self.methods.push((&c.name.name, params));
            }
            // `import { A as B }`: `extends B` is of `A`. Rare: every `A` renamed counts.
            ast::ItemKind::Import(i) => {
                let renamed = i.names.iter().filter(|n| n.alias.is_some());
                self.extended.extend(renamed.map(|n| n.name.name.as_str()));
            }
            _ => {}
        }
    }
}

/// The parameters of `f` that its body and its parameters' defaults only call.
fn only_called_of(f: &ast::FnDecl) -> Vec<Span> {
    let mut uses = Uses::default();
    visit::walk_fn(f, &mut uses);
    if uses.names.contains_key("arguments") {
        return vec![];
    }
    let plain = |p: &&ast::Param| {
        let other = uses.names.get(p.name.name.as_str());
        p.pattern.is_none() && other.is_none_or(|n| *n == 0)
    };
    let params = f.sig.params.iter().filter(plain);
    params.map(|p| p.name.span).collect()
}

/// How often each name is written otherwise than called.
#[derive(Default)]
struct Uses<'a> {
    names: FxHashMap<&'a str, i32>,
}

impl<'a> Visit<'a> for Uses<'a> {
    fn expr(&mut self, e: &'a ast::Expr) {
        let mut add = |n: &'a ast::Ident, by| *self.names.entry(&n.name).or_default() += by;
        match &e.kind {
            E::Ident(n) => add(n, 1),
            // Its callee is visited as well.
            E::Call { callee, .. } => {
                if let E::Ident(n) = &callee.kind {
                    add(n, -1);
                }
            }
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    if let ast::ObjectProp::Shorthand(n) = p {
                        add(n, 1);
                    }
                }
            }
            // A component may be a parameter (`<F />`): every one counts as used.
            E::Jsx(_) => *self.names.entry("arguments").or_default() += 1,
            _ => {}
        }
    }
}
