//! The rename of a type parameter (`T` of `function f<T>(x: T)`), of an `infer X` and of a mapped type's
//! key. Sema keeps no reference to one. It can only be named inside what declares it, so its uses are the
//! types of that name there which no nearer declaration has: by the syntax alone, in one file.

use std::collections::HashMap;

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I, TypeExprKind as T};
use velt_syntax::visit::{self, Visit};

use super::same;
use crate::analysis::Analysis;
use crate::index;
use crate::names::Role;
use crate::text_scan;

/// A type parameter, or the `infer X` of one type that are one.
struct TypeParameter<'a> {
    name: &'a str,
    declared: Vec<Span>,
    /// What holds its declaration and every use.
    within: Span,
}

/// The texts that rename the type parameter at `offset` to `new`, and where it is declared, or why it
/// can't be renamed; `None` where none is.
pub(super) fn rename(analysis: &Analysis, offset: u32, new: &str) -> Option<super::Rename> {
    let module = &analysis.module().ast;
    let mut found = TypeParameters::default();
    visit::walk_module(module, &mut Whole(&mut found));
    let this = found.at(offset)?;
    let param = &found.all[this];
    let mut at: Vec<Span> = param.declared.clone();
    at.extend(
        found
            .uses
            .iter()
            .filter(|(_, p)| **p == this)
            .map(|(s, _)| *s),
    );
    at.sort_unstable_by_key(|s| s.lo);
    at.dedup();
    Some(match found.changed_by(analysis, this, &at, new) {
        Some(other) => {
            let (line, _) = analysis.sm.line_col(analysis.file(), other);
            Err(format!(
                "`{new}` cannot take the place of the type parameter `{}`: line {line} would mean something else",
                param.name
            ))
        }
        None => {
            let edits = at.into_iter().map(|s| (s, new.to_string()));
            Ok((edits.collect(), param.declared[0]))
        }
    })
}

/// The type parameters of a module, and which of them each type is.
#[derive(Default)]
struct TypeParameters<'a> {
    all: Vec<TypeParameter<'a>>,
    /// By where a type stands. What is around is visited first, so the nearest declaration is noted last.
    uses: HashMap<Span, usize>,
    /// The names of the types declared in functions, which may hide a type parameter.
    inner: Vec<&'a ast::Ident>,
}

impl<'a> TypeParameters<'a> {
    /// The one declared or used at `offset`.
    fn at(&self, offset: u32) -> Option<usize> {
        let covers = |s: &Span| s.lo <= offset && offset <= s.hi;
        let declared = (self.all.iter()).position(|p| p.declared.iter().any(covers));
        let used = || self.uses.iter().find(|(s, _)| covers(s)).map(|(_, p)| *p);
        declared.or_else(used)
    }

    /// The first word where `this` can be named that would be another thing with `new` as its name (at the
    /// places `at`), or that may name it unknown to the walk.
    fn changed_by(&self, analysis: &Analysis, this: usize, at: &[Span], new: &str) -> Option<u32> {
        let param = &self.all[this];
        let within = |s: Span| param.within.lo <= s.lo && s.hi <= param.within.hi;
        let hides =
            |id: &&&ast::Ident| within(id.span) && (id.name == param.name || id.name == new);
        if let Some(id) = self.inner.iter().find(hides) {
            return Some(id.span.lo);
        }
        let mut names = same::resolved(analysis, &HashMap::new());
        let names = names.remove(&analysis.root)?;
        let of_others: Vec<(Span, &str)> = (self.all.iter())
            .flat_map(|p| p.declared.iter().map(|s| (*s, p.name)))
            .chain(self.uses.iter().map(|(s, p)| (*s, self.all[*p].name)))
            .filter(|(s, _)| !at.contains(s))
            .collect();
        let text = analysis.sm.get(analysis.file()).text();
        for t in text_scan::scan(text, text.len()) {
            let word = &text[t.lo as usize..t.hi as usize];
            if t.lo < param.within.lo || t.hi > param.within.hi {
                continue;
            }
            let has = |role| names.at.contains_key(&(t.lo, role));
            let is_param = of_others.iter().any(|(s, _)| s.lo == t.lo);
            let is_here = at.iter().any(|s| s.lo == t.lo);
            // `(x: T) => R`, `[x: A]`: the names in such types say nothing.
            let after = text[t.hi as usize..].trim_start();
            let is_nothing = after.starts_with(':')
                || after.starts_with("?:")
                || names.texts.iter().any(|s| s.lo <= t.lo && t.hi <= s.hi);
            let as_before = match word {
                _ if is_here => true,
                w if w == new => {
                    !is_param
                        && !has(Role::Own)
                        && !has(Role::Type)
                        && (has(Role::Outer) || is_nothing)
                }
                w if w == param.name => {
                    is_param || has(Role::Own) || has(Role::Outer) || is_nothing
                }
                _ => true,
            };
            if !as_before {
                return Some(t.lo);
            }
        }
        None
    }

    /// Declares `param`: what `walk` visits of its name is it.
    fn declare(&mut self, param: TypeParameter<'a>, walk: impl Fn(&mut dyn Visit<'a>)) {
        let mut types = Whole(&mut Named(param.name, vec![]));
        walk(&mut types);
        let this = self.all.len();
        self.uses
            .extend(types.0 .1.iter().map(|span| (*span, this)));
        self.all.push(param);
    }

    fn generics(
        &mut self,
        params: &'a [ast::GenericParam],
        within: Span,
        walk: impl Fn(&mut dyn Visit<'a>),
    ) {
        for p in params {
            let param = TypeParameter {
                name: &p.name.name,
                declared: vec![p.name.span],
                within,
            };
            self.declare(param, &walk);
        }
    }

    fn signature(&mut self, sig: &'a ast::FnSig, within: Span) {
        self.generics(&sig.generics, within, |v| sig_types(sig, v));
    }

    /// A function or method, and the signatures before it, each of which has type parameters of its own.
    fn function(&mut self, f: &'a ast::FnDecl, within: Span) {
        f.overloads.iter().for_each(|s| self.signature(s, within));
        self.generics(&f.sig.generics, within, |v| {
            visit::walk_fn(f, v);
            this_type(&f.sig, v);
        });
    }
}

impl<'a> Visit<'a> for TypeParameters<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        let within = item.span;
        match &item.kind {
            I::Function(f) => self.function(f, within),
            I::ExternFn(sig) => self.signature(sig, within),
            I::Class(t) | I::Struct(t) => {
                self.generics(&t.generics, within, |v| {
                    visit::walk_type_decl(t, v);
                    overloads(item, v);
                });
                t.methods
                    .iter()
                    .for_each(|m| self.function(&m.decl, within));
            }
            I::Interface(i) => {
                self.generics(&i.generics, within, |v| {
                    visit::walk_interface(i, v);
                    field_defaults(i, v);
                });
                for m in &i.methods {
                    self.generics(&m.sig.generics, within, |v| {
                        sig_types(&m.sig, v);
                        m.body.iter().for_each(|b| visit::walk_block(b, v));
                    });
                }
                i.call_sigs
                    .iter()
                    .for_each(|s| self.signature(&s.sig, within));
            }
            I::TypeAlias(a) => self.generics(&a.generics, within, |v| {
                bounds(&a.generics, v);
                visit::walk_type(&a.ty, v);
            }),
            I::Extend(x) => {
                self.generics(&x.generics, within, |v| {
                    bounds(&x.generics, v);
                    visit::walk_type(&x.target, v);
                    x.implements.iter().for_each(|t| visit::walk_type(t, v));
                    x.methods.iter().for_each(|m| visit::walk_fn(&m.decl, v));
                    overloads(item, v);
                });
                x.methods
                    .iter()
                    .for_each(|m| self.function(&m.decl, within));
            }
            I::Enum(_) | I::Var(_) | I::Import(_) | I::Augment(_) | I::Namespace(_) => {}
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::Item(item) = &s.kind {
            self.inner.extend(index::item_names(item));
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Arrow { type_params, .. } => {
                self.generics(type_params, e.span, |v| visit::walk_expr(e, v));
            }
            E::Function(f) => self.function(f, e.span),
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    if let ast::ObjectProp::Method(f) = p {
                        self.function(f, e.span);
                    }
                }
            }
            _ => {}
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        match &t.kind {
            T::GenericFunction { type_params, .. } => {
                self.generics(type_params, t.span, |v| visit::walk_type(t, v));
            }
            T::Callable { sigs, .. } => sigs.iter().for_each(|s| self.signature(&s.sig, t.span)),
            // The key names no type in what it goes over.
            T::Mapped(m) => {
                let param = TypeParameter {
                    name: &m.param.name,
                    declared: vec![m.param.span],
                    within: t.span,
                };
                self.declare(param, |v| {
                    m.name.iter().for_each(|n| visit::walk_type(n, v));
                    visit::walk_type(&m.value, v);
                });
            }
            T::Conditional(c) => {
                let mut infers = Infers::default();
                visit::walk_type(&c.extends, &mut infers);
                let mut of: Vec<TypeParameter> = vec![];
                for id in infers.own() {
                    match of.iter_mut().find(|p| p.name == id.name) {
                        Some(p) => p.declared.push(id.span),
                        None => of.push(TypeParameter {
                            name: &id.name,
                            declared: vec![id.span],
                            within: t.span,
                        }),
                    }
                }
                for param in of {
                    self.declare(param, |v| visit::walk_type(&c.then, v));
                }
            }
            _ => {}
        }
    }
}

/// The `infer X` in a type.
#[derive(Default)]
struct Infers<'a> {
    all: Vec<&'a ast::Ident>,
    /// The conditional types in it have theirs.
    inner: Vec<Span>,
}

impl<'a> Infers<'a> {
    fn own(self) -> impl Iterator<Item = &'a ast::Ident> {
        let Infers { all, inner } = self;
        let own = move |id: &&ast::Ident| {
            let mut around = inner.iter();
            !around.any(|c| c.lo <= id.span.lo && id.span.hi <= c.hi)
        };
        all.into_iter().filter(own)
    }
}

impl<'a> Visit<'a> for Infers<'a> {
    fn ty(&mut self, t: &'a ast::TypeExpr) {
        match &t.kind {
            T::Infer(id) => self.all.push(id),
            T::Conditional(c) => self.inner.push(c.extends.span),
            _ => {}
        }
    }
}

/// Where the types of a name stand.
struct Named<'n>(&'n str, Vec<Span>);

impl<'a> Visit<'a> for Named<'_> {
    fn ty(&mut self, t: &'a ast::TypeExpr) {
        if let T::Named { path, .. } = &t.kind {
            if let [id] = path.as_slice() {
                if id.name == self.0 {
                    self.1.push(id.span);
                }
            }
        }
    }
}

/// `V` on a walk that also goes where [`visit::walk_module`] doesn't: the defaults in patterns, those of an
/// arrow's parameters and of an interface's fields, the signatures before a function and the type of its
/// `this`.
struct Whole<'v, V>(&'v mut V);

impl<'a, V: Visit<'a>> Visit<'a> for Whole<'_, V> {
    fn item(&mut self, item: &'a ast::Item) {
        self.0.item(item);
        overloads(item, self);
        if let I::Interface(i) = &item.kind {
            field_defaults(i, self);
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        self.0.function(sig, body);
        for p in sig.params.iter().filter_map(|p| p.pattern.as_ref()) {
            visit::walk_pattern(p, self);
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        self.0.stmt(s);
        match &s.kind {
            ast::StmtKind::ForOf { pattern, .. } => visit::walk_pattern(pattern, self),
            ast::StmtKind::Try {
                catch: Some((Some(pattern), _)),
                ..
            } => visit::walk_pattern(pattern, self),
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.0.var_decl(v);
        visit::walk_pattern(&v.pattern, self);
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.0.expr(e);
        if let E::Arrow { params, .. } = &e.kind {
            for p in params {
                p.pattern.iter().for_each(|p| visit::walk_pattern(p, self));
                p.default.iter().for_each(|d| visit::walk_expr(d, self));
            }
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        self.0.ty(t);
    }
}

fn overloads<'a>(item: &'a ast::Item, v: &mut dyn Visit<'a>) {
    let mut before = |f: &'a ast::FnDecl| {
        for sig in &f.overloads {
            sig_types(sig, v);
        }
        this_type(&f.sig, v);
    };
    match &item.kind {
        I::Function(f) => before(f),
        I::Class(t) | I::Struct(t) => t.methods.iter().for_each(|m| before(&m.decl)),
        I::Extend(x) => x.methods.iter().for_each(|m| before(&m.decl)),
        _ => {}
    }
}

/// The types of a signature, that of its `this` too.
fn sig_types<'a>(sig: &'a ast::FnSig, v: &mut dyn Visit<'a>) {
    visit::walk_sig_types(sig, v);
    this_type(sig, v);
}

fn this_type<'a>(sig: &'a ast::FnSig, v: &mut dyn Visit<'a>) {
    sig.this_param.iter().for_each(|t| visit::walk_type(t, v));
}

fn field_defaults<'a>(i: &'a ast::InterfaceDecl, v: &mut dyn Visit<'a>) {
    for value in i.fields.iter().filter_map(|f| f.default.as_ref()) {
        visit::walk_expr(value, v);
    }
}

fn bounds<'a>(params: &'a [ast::GenericParam], v: &mut dyn Visit<'a>) {
    for t in params
        .iter()
        .flat_map(|p| p.bounds.iter().chain(&p.default))
    {
        visit::walk_type(t, v);
    }
}
