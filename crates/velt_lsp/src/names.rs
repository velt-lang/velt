//! What every name of a program denotes, by its syntax alone: scopes, imports and exports, without the
//! check of a body. A rename is held against it ([`crate::rename`]): with the edits made, each name has to
//! denote what it did.
//!
//! Not resolved, but known by their letters alone: the member of a value (`o.x`, whose type it takes a
//! check to know), a property, a key of an `any`, and a type where a function or a namespace declares one
//! of that name. A word in a string or a comment is no name. A word the walk doesn't come across at all
//! isn't in [`Names::at`]: whoever compares has to refuse what depends on it.

use std::collections::{BTreeMap, HashMap, HashSet};

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, Ident, ItemKind as I};
use velt_syntax::visit::{self, Visit};

use crate::index;

mod expressions;

/// A module: its tree, and the module each specifier of its imports names.
pub struct Module<'a> {
    pub ast: &'a ast::Module,
    pub text: &'a str,
    pub imports: HashMap<&'a str, usize>,
}

/// A place in a module's text.
pub type Place = (usize, u32);

/// What a name denotes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    /// What is declared at these places: one, or several that are one name (parts of an interface, a type
    /// and a value). A module's own declarations wherever it is named, or an inner one.
    Declared(Vec<Place>),
    /// `import * as ns`: a module.
    Namespace(usize),
    /// A property, or something else that is named by its letters: also a name nothing declares.
    Letters(String),
}

/// How a name stands where it does: in `{ x }` it stands as both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// A name of another module, or a property's.
    Outer,
    /// A name of this module: a declaration, or a use as a value.
    Own,
    /// A use as a type. The class of `new C()` is one and a value as well.
    Type,
}

/// The names of one module, by where they stand.
#[derive(Default)]
pub struct Names {
    pub at: BTreeMap<(u32, Role), What>,
    /// The final name of a type path, such as `T` in `N.T`. Only this part can
    /// be resolved to a type by the check, even where syntax has just the letters.
    pub type_ends: BTreeMap<(u32, Role), Span>,
    /// Uses that syntax resolves. The check doesn't record each: keys and type queries, for instance, may be
    /// folded away before.
    pub values: Vec<Span>,
    /// An expression's written name and the declaration it renames with.
    pub expressions: Vec<(Span, Span)>,
    /// The names that are given twice: in one scope, at the top of the module, or among its exports.
    pub twice: Vec<String>,
    /// What it exports, by name.
    pub public: Vec<String>,
    /// Where a name is given that only others see: `g` of `export { f as g }`.
    pub given_outside: Vec<u32>,
    /// JSX text and fixed symbol keys, in which no word refers to a local.
    pub texts: Vec<Span>,
}

impl Names {
    // The parser turns [Symbol.iterator] and [globalThis.Symbol.iterator]
    // into the same fixed property. An ordinary computed key such as [K]
    // or an index expression still has its own name lookup.
    fn symbol_key(&mut self, id: &Ident) {
        if id.name.starts_with("[Symbol.") {
            self.texts.push(id.span);
        }
    }
}

/// The names of the modules `of`.
pub fn resolve(modules: &[Module], of: &[usize]) -> HashMap<usize, Names> {
    let program = Program {
        modules,
        tops: modules.iter().map(|m| Top::of(m.ast)).collect(),
    };
    of.iter().map(|&m| (m, program.names(m))).collect()
}

/// What a module declares and imports, by name.
#[derive(Default)]
struct Top<'a> {
    own: HashMap<&'a str, Vec<u32>>,
    /// The module's specifier, and the name there (`None`: all of it, as a namespace).
    imported: HashMap<&'a str, (&'a str, Option<&'a str>)>,
    /// Every name given at the top, with where; the parts of an interface once.
    given: Vec<&'a Ident>,
}

impl<'a> Top<'a> {
    fn of(module: &'a ast::Module) -> Top<'a> {
        let mut top = Top::default();
        for item in &module.items {
            if let I::Import(import) = &item.kind {
                if item.exported {
                    continue;
                }
                for n in &import.names {
                    let given = n.alias.as_ref().unwrap_or(&n.name);
                    let from = (import.from.as_str(), Some(n.name.name.as_str()));
                    top.imported.insert(&given.name, from);
                    top.given.push(given);
                }
                if let Some(ns) = &import.namespace {
                    top.imported.insert(&ns.name, (&import.from, None));
                    top.given.push(ns);
                }
                continue;
            }
            let mut names = index::item_names(item);
            if let I::Namespace(n) = &item.kind {
                names.push(&n.name);
            }
            let is_part = matches!(&item.kind, I::Interface(_) | I::Namespace(_));
            for id in names {
                let own = top.own.entry(&id.name).or_default();
                if !is_part || own.is_empty() {
                    top.given.push(id);
                }
                own.push(id.span.lo);
            }
        }
        top
    }
}

struct Program<'a> {
    modules: &'a [Module<'a>],
    tops: Vec<Top<'a>>,
}

impl<'a> Program<'a> {
    /// What `name` is at the top of module `m`.
    fn top(&self, m: usize, name: &str, seen: &mut HashSet<(usize, String)>) -> Option<What> {
        let top = &self.tops[m];
        if let Some(own) = top.own.get(name) {
            return Some(What::Declared(own.iter().map(|lo| (m, *lo)).collect()));
        }
        let (from, name) = top.imported.get(name)?;
        let from = *self.modules[m].imports.get(from)?;
        match name {
            Some(name) => self.exported(from, name, seen),
            None => Some(What::Namespace(from)),
        }
    }

    /// What module `m` exports as `name`.
    fn exported(&self, m: usize, name: &str, seen: &mut HashSet<(usize, String)>) -> Option<What> {
        if !seen.insert((m, name.to_string())) {
            return None;
        }
        let mut of_all = vec![];
        for item in self.modules[m].ast.items.iter().filter(|i| i.exported) {
            let I::Import(import) = &item.kind else {
                let mut names = index::item_names(item);
                if let I::Namespace(n) = &item.kind {
                    names.push(&n.name);
                }
                if names.iter().any(|id| id.name == name) {
                    return self.top(m, name, seen);
                }
                continue;
            };
            let target = self.modules[m].imports.get(import.from.as_str()).copied();
            if import.namespace.as_ref().is_some_and(|ns| ns.name == name) {
                return target.map(What::Namespace);
            }
            for n in &import.names {
                if n.alias.as_ref().unwrap_or(&n.name).name == name {
                    return match import.from.is_empty() {
                        true => self.top(m, &n.name.name, seen),
                        false => self.exported(target?, &n.name.name, seen),
                    };
                }
            }
            if import.all && name != "default" {
                of_all.extend(target);
            }
        }
        of_all
            .into_iter()
            .find_map(|t| self.exported(t, name, seen))
    }

    fn names(&self, m: usize) -> Names {
        let module = self.modules[m].ast;
        let (uses, twice) = velt_syntax::scope::uses(module);
        let top = &self.tops[m];
        let given: HashSet<Span> = top.given.iter().map(|id| id.span).collect();
        let is_top = |id: &Ident| {
            let own = top.own.get(id.name.as_str());
            given.contains(&id.span) || own.is_some_and(|own| own.contains(&id.span.lo))
        };
        let letters = |name: &str| What::Letters(name.to_string());
        let own = |name: &str| (self.top(m, name, &mut HashSet::new())).unwrap_or(letters(name));
        let exported = |from: usize, name: &str| {
            let found = self.exported(from, name, &mut HashSet::new());
            found.unwrap_or(letters(name))
        };
        let mut out = Names {
            at: BTreeMap::new(),
            twice: twice.iter().map(|id| id.name.clone()).collect(),
            ..Names::default()
        };
        for &(id, declared) in &uses {
            // The parser supplies Object.keys for a for-in loop. Its
            // zero-width Object never refers to a local of that name.
            if id.span.lo == id.span.hi && id.name == "Object" {
                continue;
            }
            let what = match declared {
                Some(d) if !is_top(d) => What::Declared(vec![(m, d.span.lo)]),
                Some(d) => own(&d.name),
                None => letters(&id.name),
            };
            // The check records no use where the value beside it is an `any`'s (`o.n * 3 + x`), or where a
            // condition reads one that a cast from it gave.
            let written = self.modules[m]
                .text
                .get(id.span.lo as usize..id.span.hi as usize);
            if declared.is_some() && written == Some(&id.name) {
                out.values.push(id.span);
            }
            out.at.insert((id.span.lo, Role::Own), what);
        }
        let mut found = Found::default();
        visit::walk_module(module, &mut found);
        found
            .expressions
            .record(m, self.modules[m].text, &uses, &mut out);
        out.texts = std::mem::take(&mut found.texts);
        for id in &found.declared {
            let what = match is_top(id) {
                true => own(&id.name),
                false => What::Declared(vec![(m, id.span.lo)]),
            };
            out.at.insert((id.span.lo, Role::Own), what);
        }
        out.values.extend(found.values);
        for id in found.letters {
            out.symbol_key(id);
            if let Some(key) = velt_syntax::computed_key_name(id) {
                // In an object literal the key has a lexical scope. In a class
                // or an interface it names a module constant. For an enum key
                // such as [Key.Size], only Key names the enum. The parser
                // omits whitespace from the path, so use only its first span.
                let first = key.split('.').next().unwrap_or(key);
                let mut span = id.span;
                span.hi = span.lo + first.len() as u32;
                out.at
                    .entry((span.lo, Role::Own))
                    .or_insert_with(|| own(first));
                out.values.push(span);
            } else {
                out.at.insert((id.span.lo, Role::Outer), letters(&id.name));
            }
        }
        for path in &found.types {
            let Some(last) = path.last() else { continue };
            // The constructor in new Map() is a value. When there is no
            // such value in scope, a type alias or interface called Map
            // does not supply it. Keep the value lookup alone in that case,
            // and where the value is another thing than the type: a variable
            // that holds a class.
            if path.len() == 1 && found.constructors.contains(&last.span.lo) {
                match out.at.get(&(last.span.lo, Role::Own)) {
                    Some(What::Letters(_)) => continue,
                    Some(value) if *value != own(&last.name) => continue,
                    _ => {}
                }
            }
            let last = last.span;
            let role = if path.len() == 1 {
                Role::Type
            } else {
                Role::Outer
            };
            out.type_ends.insert((last.lo, role), last);
            if let Some(&decl) = found.signature_types.get(&last.lo) {
                out.at
                    .insert((last.lo, Role::Type), What::Declared(vec![(m, decl)]));
                continue;
            }
            let first = &path[0].name;
            // By its letters where an inner declaration may be meant.
            // In `namespace A { namespace B { ... } type X = B.T }`, only
            // the qualified B belongs to the nested namespace.
            let nested = || {
                found.nested.get(first.as_str()).is_some_and(|blocks| {
                    blocks
                        .iter()
                        .any(|b| b.lo <= path[0].span.lo && last.hi <= b.hi)
                })
            };
            let by_letters = found.inner_types.contains(first.as_str())
                || path.len() > 1 && nested()
                || path.len() == 1 && velt_sema::is_built_in_type_name(first);
            let what = match by_letters {
                true => letters(first),
                false => own(first),
            };
            out.at.insert((path[0].span.lo, Role::Type), what.clone());
            if let Some(id) = path.get(1) {
                let what = match what {
                    What::Namespace(from) => exported(from, &id.name),
                    _ => letters(&id.name),
                };
                out.at.insert((id.span.lo, Role::Outer), what);
            }
            for id in path.iter().skip(2) {
                out.at.insert((id.span.lo, Role::Outer), letters(&id.name));
            }
        }
        for (opening, closing) in &found.closing {
            if let Some(what) = out.at.get(&(opening.span.lo, Role::Own)).cloned() {
                out.at.insert((closing.span.lo, Role::Own), what);
            }
        }
        for (object, id) in &found.members {
            out.symbol_key(id);
            let object = object.and_then(|o| out.at.get(&(o.span.lo, Role::Own)));
            let what = match object {
                Some(What::Namespace(from)) => exported(*from, &id.name),
                _ => letters(&id.name),
            };
            out.at.insert((id.span.lo, Role::Outer), what);
        }
        let mut public: Vec<&str> = vec![];
        for item in &module.items {
            let I::Import(import) = &item.kind else {
                if item.exported {
                    let names = index::item_names(item);
                    public.extend(names.iter().map(|id| id.name.as_str()));
                }
                continue;
            };
            let from = self.modules[m].imports.get(import.from.as_str()).copied();
            for n in &import.names {
                let is_list = item.exported && import.from.is_empty();
                let what = match (is_list, from) {
                    (true, _) => own(&n.name.name),
                    (false, Some(from)) => exported(from, &n.name.name),
                    (false, None) => letters(&n.name.name),
                };
                let role = if is_list { Role::Own } else { Role::Outer };
                out.at.insert((n.name.span.lo, role), what);
                let given = n.alias.as_ref().unwrap_or(&n.name);
                match item.exported {
                    true => {
                        public.push(&given.name);
                        out.given_outside.push(given.span.lo);
                    }
                    false => _ = out.at.insert((given.span.lo, Role::Own), own(&given.name)),
                }
            }
        }
        // (An interface's parts, and a type beside a value, are one export each.)
        public.sort_unstable();
        out.public = public.iter().map(|name| name.to_string()).collect();
        let again = public.windows(2).filter(|w| w[0] == w[1]);
        out.twice.extend(again.map(|w| w[0].to_string()));
        let mut names: Vec<&str> = top.given.iter().map(|id| id.name.as_str()).collect();
        names.sort_unstable();
        let again = names.windows(2).filter(|w| w[0] == w[1]);
        out.twice.extend(again.map(|w| w[0].to_string()));
        out.twice.sort_unstable();
        out
    }
}

/// The names a walk of a module finds that its scopes ([`velt_syntax::scope::uses`]) don't have.
#[derive(Default)]
struct Found<'a> {
    expressions: expressions::Expressions<'a>,
    /// Names that are declared.
    declared: Vec<&'a Ident>,
    /// Properties, by themselves.
    letters: Vec<&'a Ident>,
    /// `a.b`: a name before the point, if that is all there is, and the one after it.
    members: Vec<(Option<&'a Ident>, &'a Ident)>,
    values: Vec<Span>,
    types: Vec<&'a [Ident]>,
    constructors: HashSet<u32>,
    /// A parameter or return type spelled as a type parameter of its own signature.
    signature_types: HashMap<u32, u32>,
    /// Type parameters and the types declared in functions.
    inner_types: HashSet<&'a str>,
    /// A nested namespace can share its name with a type in the module.
    nested: HashMap<&'a str, Vec<Span>>,
    /// `<Card>` and `</Card>`.
    closing: Vec<(&'a Ident, &'a Ident)>,
    texts: Vec<Span>,
}

impl<'a> Found<'a> {
    fn generics(&mut self, params: &'a [ast::GenericParam]) {
        for p in params {
            self.inner_type(&p.name);
            // (The walk leaves out the defaults, and an element's type arguments.)
            p.default.iter().for_each(|t| visit::walk_type(t, self));
        }
    }

    /// A name that is a type somewhere inside the module.
    fn inner_type(&mut self, id: &'a Ident) {
        self.inner_types.insert(&id.name);
        self.letters.push(id);
    }

    fn pattern(&mut self, p: &'a ast::Pattern) {
        // A module's walk doesn't visit the default values.
        visit::walk_pattern(p, self);
        self.parts(p);
    }

    fn parts(&mut self, p: &'a ast::Pattern) {
        match &p.kind {
            ast::PatternKind::Ident(id) => self.declared.push(id),
            ast::PatternKind::Wildcard => {}
            ast::PatternKind::Object { fields, rest } => {
                for (key, p) in fields {
                    self.letters.push(key);
                    self.parts(p);
                }
                self.declared.extend(rest);
            }
            ast::PatternKind::Array { elems, rest } => {
                elems.iter().for_each(|p| self.parts(p));
                self.declared.extend(rest);
            }
            ast::PatternKind::Default { pattern, .. } => self.parts(pattern),
        }
    }

    fn signature(&mut self, sig: &'a ast::FnSig) {
        self.generics(&sig.generics);
        if !sig.generics.is_empty() {
            for ty in sig.params.iter().map(|p| &p.ty).chain(&sig.ret) {
                let ast::TypeExprKind::Named { path, .. } = &ty.kind else {
                    continue;
                };
                let [id] = path.as_slice() else { continue };
                if let Some(p) = sig.generics.iter().find(|p| p.name.name == id.name) {
                    self.signature_types.insert(id.span.lo, p.name.span.lo);
                }
            }
        }
        for p in &sig.params {
            match &p.pattern {
                Some(p) => self.pattern(p),
                None => self.declared.push(&p.name),
            }
        }
    }

    /// The walk visits the types of an implementation, not those of the signatures before it.
    fn overload(&mut self, sig: &'a ast::FnSig) {
        self.signature(sig);
        visit::walk_sig_types(sig, self);
    }

    /// A method: a property that is one function.
    fn method(&mut self, f: &'a ast::FnDecl) {
        self.letters.push(&f.sig.name);
        for sig in &f.overloads {
            self.letters.push(&sig.name);
            self.overload(sig);
        }
        self.signature(&f.sig);
    }

    fn element(&mut self, el: &'a ast::JsxElement) {
        use ast::{JsxAttr, JsxAttrName, JsxAttrValue, JsxChild, JsxName};
        el.type_args.iter().for_each(|t| visit::walk_type(t, self));
        let names = [&el.name, &el.closing_name];
        for name in names.into_iter().flatten() {
            if let JsxName::Member(path) = name {
                for (i, id) in path.iter().enumerate().skip(1) {
                    self.members.push(((i == 1).then(|| &path[0]), id));
                }
            }
        }
        if let (Some(open), Some(close)) = (el.tag_root(), &el.closing_name) {
            match close {
                JsxName::Ident(id) => self.closing.push((open, id)),
                JsxName::Member(path) => self.closing.extend(path.first().map(|id| (open, id))),
                JsxName::Namespaced(..) => {}
            }
        }
        for attr in &el.attrs {
            if let JsxAttr::Named { name, value, .. } = attr {
                if let JsxAttrName::Ident(id) = name {
                    self.letters.push(id);
                }
                if let Some(JsxAttrValue::Element(inner)) = value {
                    self.element(inner);
                }
            }
        }
        for child in &el.children {
            match child {
                JsxChild::Element(inner) => self.element(inner),
                JsxChild::Text { span, .. } => self.texts.push(*span),
                _ => {}
            }
        }
    }
}

impl<'a> Visit<'a> for Found<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            I::Function(f) => {
                self.declared.push(&f.sig.name);
                for sig in &f.overloads {
                    self.declared.push(&sig.name);
                    self.overload(sig);
                }
                self.signature(&f.sig);
            }
            I::ExternFn(sig) => {
                self.declared.push(&sig.name);
                self.signature(sig);
            }
            I::Class(t) | I::Struct(t) => {
                self.expressions.classes.push(&t.name);
                self.declared.push(&t.name);
                self.generics(&t.generics);
                self.letters.extend(t.fields.iter().map(|f| &f.name));
                if let Some(c) = &t.constructor {
                    self.signature(&c.sig);
                }
                t.methods.iter().for_each(|m| self.method(&m.decl));
            }
            I::Interface(i) => {
                self.declared.push(&i.name);
                self.generics(&i.generics);
                self.letters.extend(i.fields.iter().map(|f| &f.name));
                for m in &i.methods {
                    self.letters.push(&m.sig.name);
                    self.signature(&m.sig);
                }
            }
            I::Enum(e) => {
                self.declared.push(&e.name);
                self.letters.extend(e.variants.iter().map(|v| &v.name));
            }
            I::TypeAlias(a) => {
                self.declared.push(&a.name);
                self.generics(&a.generics);
            }
            I::Extend(x) => {
                self.generics(&x.generics);
                x.methods.iter().for_each(|m| self.method(&m.decl));
            }
            I::Namespace(n) => {
                self.declared.push(&n.name);
                // Its names are inner ones.
                let names = n.items.iter().flat_map(index::item_names);
                self.inner_types.extend(names.map(|id| id.name.as_str()));
                for child in &n.items {
                    if let I::Namespace(inner) = &child.kind {
                        self.nested
                            .entry(&inner.name.name)
                            .or_default()
                            .push(item.span);
                    }
                }
            }
            I::Var(_) | I::Import(_) | I::Augment(_) => {}
        }
    }

    // Each kind of node is named here, without an arm for the rest: a new one has to say which names
    // it holds before this compiles.
    fn stmt(&mut self, s: &'a ast::Stmt) {
        use ast::StmtKind as S;
        match &s.kind {
            S::ForOf { pattern, .. } => self.pattern(pattern),
            S::Try { catch, .. } => {
                if let Some((Some(pattern), _)) = catch {
                    self.pattern(pattern);
                }
            }
            S::Item(item) => {
                let names = index::item_names(item);
                self.inner_types
                    .extend(names.into_iter().map(|id| id.name.as_str()));
            }
            S::Labeled { label, .. } => self.letters.push(label),
            S::Break(label) | S::Continue(label) => self.letters.extend(label),
            // What these hold are expressions, statements and declarations.
            S::Var(_)
            | S::Expr(_)
            | S::Return(_)
            | S::If { .. }
            | S::While { .. }
            | S::DoWhile { .. }
            | S::For { .. }
            | S::Block(_)
            | S::Throw(_)
            | S::Switch { .. }
            | S::Unsafe(_)
            | S::Empty => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.pattern(&v.pattern);
        if let (ast::VarKind::Const, ast::PatternKind::Ident(id), Some(E::Function(f))) =
            (v.kind, &v.pattern.kind, v.init.as_ref().map(|e| &e.kind))
        {
            if f.sig.is_generator && id.name == f.sig.name.name {
                self.expressions.generators.insert(f.sig.name.span.lo, id);
            }
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        use ast::TypeExprKind as T;
        match &t.kind {
            T::Named { path, .. } => self.types.push(path),
            // `typeof a.b`: `a` is a value (`velt_syntax::scope::uses`).
            T::Query(path) => {
                self.values.extend(path.first().map(|id| id.span));
                for (i, id) in path.iter().enumerate().skip(1) {
                    self.members.push(((i == 1).then(|| &path[0]), id));
                }
            }
            T::Object(fields) => self.letters.extend(fields.iter().map(|f| &f.name)),
            T::IndexSig { fields, key, .. } => {
                self.letters.extend(fields.iter().map(|f| &f.name));
                self.letters.push(&key.name);
            }
            T::GenericFunction { type_params, .. } => self.generics(type_params),
            T::Callable { sigs, .. } => sigs.iter().for_each(|s| self.signature(&s.sig)),
            T::Infer(id) => self.inner_type(id),
            T::Mapped(m) => self.inner_type(&m.param),
            // What these hold are types, or (a predicate's parameter) a value.
            T::Array(_)
            | T::Tuple { .. }
            | T::TupleRest(_)
            | T::TupleOptional(_)
            | T::Function { .. }
            | T::Construct { .. }
            | T::Union(_)
            | T::Intersection(_)
            | T::Indexed { .. }
            | T::Literal(_)
            | T::KeyOf(_)
            | T::Conditional(_)
            | T::TemplateLiteral { .. }
            | T::Null
            | T::Undefined
            | T::Void
            | T::Predicate { .. }
            | T::Weak(_) => {}
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        if matches!(e.kind, E::Arrow { .. } | E::Function(_)) {
            self.expressions.functions.push(e.span);
        }
        match &e.kind {
            E::Member { object, prop, .. } => {
                let object = match &object.kind {
                    E::Ident(id) => Some(id),
                    _ => None,
                };
                self.members.push((object, prop));
            }
            E::Index { index, .. }
            | E::Binary {
                op: ast::BinaryOp::In,
                lhs: index,
                ..
            } => {
                // A folded index need not leave a reference, for instance
                // when the call in o[Kind.Name]() is through an any.
                let mut first = &**index;
                while let E::Member { object, .. } = &first.kind {
                    first = object;
                }
                if let E::Ident(id) = &first.kind {
                    self.values.push(id.span);
                }
            }
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    match p {
                        ast::ObjectProp::KeyValue(key, _) | ast::ObjectProp::Shorthand(key) => {
                            self.letters.push(key);
                        }
                        ast::ObjectProp::Method(f) => self.method(f),
                        ast::ObjectProp::Spread(_) => {}
                    }
                }
            }
            E::Function(f) => {
                self.declared.push(&f.sig.name);
                self.signature(&f.sig);
            }
            E::Arrow {
                type_params,
                params,
                ..
            } => {
                self.generics(type_params);
                for p in params {
                    match &p.pattern {
                        Some(p) => self.pattern(p),
                        None => self.declared.push(&p.name),
                    }
                    if let Some(default) = &p.default {
                        visit::walk_expr(default, self);
                    }
                }
            }
            E::Jsx(element) => self.element(element),
            // A value by its name, and the class of `new` and `instanceof` as one, are
            // `velt_syntax::scope::uses`'s; what else these hold are expressions and types.
            E::New { class: ty, .. } | E::InstanceOf { ty, .. } => {
                if let ast::TypeExprKind::Named { path, .. } = &ty.kind {
                    if let [id] = path.as_slice() {
                        self.constructors.insert(id.span.lo);
                    }
                }
            }
            E::Ident(_)
            | E::Lit(_)
            | E::Template { .. }
            | E::This
            | E::Super
            | E::Unary { .. }
            | E::Binary { .. }
            | E::Assign { .. }
            | E::Update { .. }
            | E::Cond { .. }
            | E::Call { .. }
            | E::Array(_)
            | E::NumArray(_)
            | E::Spread(_)
            | E::Await(_)
            | E::Yield { .. }
            | E::Cast { .. }
            | E::Paren(_)
            | E::Comma(_)
            | E::NonNull(_)
            | E::Unsafe(_) => {}
        }
    }
}
